//! Maia-3's canonical board encoding and CPU ONNX inference.
//! Protocol source: CSSLab/maia3 (AGPL-3.0), pinned in the model qualification tool.
use super::sparring::{Prediction, Predictor, Ratings};
use crate::{local_bullet::LocalPosition, onnx_runtime::load_session};
use chess::{Board, ChessMove, Color, Piece, ALL_SQUARES};
use ort::{session::Session, value::Tensor};
use std::{collections::VecDeque, path::Path, time::Instant};

const HISTORY: usize = 8;
const CHANNELS: usize = 12;
const FEATURES: usize = HISTORY * CHANNELS + 1;
const POLICY: usize = 4352;

fn encode(position: &LocalPosition) -> Result<Vec<f32>, String> {
    let mut board: Board = position
        .starting_fen()
        .parse()
        .map_err(|_| "Invalid starting position")?;
    let start = position.history().len().saturating_sub(HISTORY - 1);
    let mut boards = VecDeque::with_capacity(HISTORY);
    if start == 0 {
        boards.push_back(board);
    }
    for (index, &mv) in position.history().iter().enumerate() {
        board = board.make_move_new(mv);
        if index + 1 >= start {
            boards.push_back(board);
        }
    }
    // At zero plies the root is already present; otherwise retain the last eight boards.
    while boards.len() > HISTORY {
        boards.pop_front();
    }
    let earliest = *boards.front().ok_or("No Maia board history")?;
    let pad = HISTORY - boards.len();
    let mut tokens = vec![0.0; 64 * FEATURES];
    for (slot, frame) in std::iter::repeat(earliest)
        .take(pad)
        .chain(boards)
        .enumerate()
    {
        let black = frame.side_to_move() == Color::Black;
        for square in ALL_SQUARES {
            if let (Some(piece), Some(color)) = (frame.piece_on(square), frame.color_on(square)) {
                let index = square.to_index() ^ if black { 56 } else { 0 };
                let channel = piece.to_index()
                    + if (color == Color::Black) ^ black {
                        6
                    } else {
                        0
                    };
                tokens[index * FEATURES + slot * CHANNELS + channel] = 1.0;
            }
        }
    }
    // Channel 96 is the official UCI inference's zero ponder-time input.
    Ok(tokens)
}

fn policy_index(mv: ChessMove, side: Color) -> usize {
    let flip = if side == Color::Black { 56 } else { 0 };
    let from = mv.get_source().to_index() ^ flip;
    let to = mv.get_dest().to_index() ^ flip;
    match mv.get_promotion() {
        None => from * 64 + to,
        Some(piece) => {
            4096 + ((from % 8) * 8 + to % 8) * 4
                + match piece {
                    Piece::Queen => 0,
                    Piece::Rook => 1,
                    Piece::Bishop => 2,
                    Piece::Knight => 3,
                    _ => unreachable!("legal generator returned an invalid promotion"),
                }
        }
    }
}

fn softmax(scores: &mut [f32]) -> Result<(), String> {
    if scores.is_empty() || scores.iter().any(|score| !score.is_finite()) {
        return Err("Invalid Maia probability inputs".into());
    }
    let max = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for score in scores.iter_mut() {
        *score = (*score - max).exp();
        sum += *score;
    }
    for score in scores.iter_mut() {
        *score /= sum;
    }
    Ok(())
}

pub(crate) struct MaiaModel {
    session: Session,
}

impl MaiaModel {
    pub(crate) fn load(model: &Path, runtime: &Path, threads: usize) -> Result<Self, String> {
        use ort::{
            tensor::TensorElementType::{Float32, Int64},
            value::ValueType,
        };
        let session = load_session(model, runtime, Some(threads.clamp(1, 4)), true)?;
        let dims = |v: &ValueType, ty, trailing: &[i64]| match v {
            ValueType::Tensor {
                ty: actual,
                dimensions,
                ..
            } => {
                *actual == ty
                    && dimensions.len() == trailing.len() + 1
                    && matches!(dimensions[0], 1 | -1)
                    && dimensions[1..] == *trailing
            }
            _ => false,
        };
        let input = &session.inputs;
        let output = &session.outputs;
        if input.len() != 3
            || !(2..=3).contains(&output.len())
            || !dims(&input[0].input_type, Float32, &[64, FEATURES as i64])
            || !dims(&input[1].input_type, Int64, &[])
            || !dims(&input[2].input_type, Int64, &[])
            || !dims(&output[0].output_type, Float32, &[POLICY as i64])
            || !dims(&output[1].output_type, Float32, &[3])
        {
            return Err("Unqualified Maia graph: require real eight-position history, int64 ratings, policy and value".into());
        }
        Ok(Self { session })
    }
}

impl Predictor for MaiaModel {
    fn predict(
        &mut self,
        position: &LocalPosition,
        ratings: Ratings,
        deadline: Instant,
    ) -> Result<Prediction, String> {
        if Instant::now() >= deadline {
            return Err("Human GM clock expired".into());
        }
        let moves: Vec<_> = chess::MoveGen::new_legal(position.board()).collect();
        if moves.is_empty() {
            return Err("No legal moves".into());
        }
        let tokens =
            Tensor::from_array(([1usize, 64, FEATURES], encode(position)?.into_boxed_slice()))
                .map_err(|e| e.to_string())?;
        let own = Tensor::from_array(([1usize], Box::new([i64::from(ratings.own)]) as Box<[i64]>))
            .map_err(|e| e.to_string())?;
        let opp = Tensor::from_array((
            [1usize],
            Box::new([i64::from(ratings.opponent)]) as Box<[i64]>,
        ))
        .map_err(|e| e.to_string())?;
        let inputs = ort::inputs![tokens, own, opp].map_err(|e| e.to_string())?;
        let output = self.session.run(inputs).map_err(|e| e.to_string())?;
        if Instant::now() >= deadline {
            return Err("Human GM inference exceeded its clock".into());
        }
        let (shape, logits) = output[0]
            .try_extract_raw_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        if shape != &[1, POLICY as i64] {
            return Err("Invalid Maia move output".into());
        }
        let (shape, value) = output[1]
            .try_extract_raw_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        if shape != &[1, 3] {
            return Err("Invalid Maia outcome output".into());
        }
        let mut wdl = [value[2], value[1], value[0]];
        softmax(&mut wdl)?;
        let mut scores: Vec<_> = moves
            .iter()
            .map(|&mv| logits[policy_index(mv, position.board().side_to_move())])
            .collect();
        softmax(&mut scores)?;
        Ok(Prediction {
            policy: moves.into_iter().zip(scores).collect(),
            wdl,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_history_is_oldest_first_and_each_black_frame_is_mirrored() {
        let mut p = LocalPosition::from_fen(&Board::default().to_string()).unwrap();
        assert!(p.play("e2e4".parse().unwrap()));
        let data = encode(&p).unwrap();
        // a1 is a white rook in every frame; black-to-move mirrors a8 and swaps color.
        assert!((0..8).all(|s| data[s * 12 + 3] == 1.0));
        // For normal white e2 is a friendly pawn, in the black frame e2 represents e7.
        assert!((0..8).all(|s| data[12 * FEATURES + s * 12] == 1.0));
        // e4's white pawn becomes an opposing pawn on e5 in the last (Black) frame.
        assert_eq!(data[36 * FEATURES + 7 * 12 + 6], 1.0);
        assert_eq!(data[36 * FEATURES + 6 * 12 + 6], 0.0);
        assert!((0..64).all(|sq| data[sq * FEATURES + 96] == 0.0));
    }
    #[test]
    fn official_promotion_order_and_mirrored_indices() {
        assert_eq!(
            policy_index("e2e4".parse().unwrap(), Color::White),
            12 * 64 + 28
        );
        assert_eq!(
            policy_index("e7e5".parse().unwrap(), Color::Black),
            12 * 64 + 28
        );
        assert_eq!(policy_index("a2b1n".parse().unwrap(), Color::Black), 4103);
        assert_eq!(policy_index("h7h8q".parse().unwrap(), Color::White), 4348);
    }
    #[test]
    fn rejects_nan_and_yields_normalized_values() {
        assert!(softmax(&mut [1.0, f32::NAN]).is_err());
        let mut scores = [1000.0, 1000.0, -1000.0];
        softmax(&mut scores).unwrap();
        assert_eq!(scores, [0.5, 0.5, 0.0]);
    }
}
