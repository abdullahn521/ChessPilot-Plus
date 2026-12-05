use chesspilot_core::{detection::detect_board, Color};
use chesspilot_runtime::vision::{BoardReader, OnnxPredictor, RgbFrame};
use std::{env, fs, path::Path, sync::atomic::AtomicBool, time::Instant};

fn squares(fen: &str) -> Vec<char> {
    let mut layout = Vec::new();
    for value in fen.chars().filter(|&value| value != '/') {
        if let Some(count) = value.to_digit(10) {
            layout.extend(std::iter::repeat_n('.', count as usize));
        } else {
            layout.push(value);
        }
    }
    layout
}

fn main() {
    let args: Vec<_> = env::args().collect();
    let model = OnnxPredictor::load(Path::new(&args[1]), Path::new(&args[2])).unwrap();
    let mut reader = BoardReader::new(model);
    let directory = Path::new(&args[3]);
    let fixtures = fs::read_to_string(directory.join("labels.tsv")).unwrap();
    for row in fixtures.lines() {
        let col: Vec<_> = row.split('\t').collect();
        let label = col[0];
        let input = RgbFrame::new(
            col[1].parse().unwrap(),
            col[2].parse().unwrap(),
            fs::read(directory.join(format!("{label}.rgb"))).unwrap(),
        )
        .unwrap();
        let start = Instant::now();
        let result = reader.get_positions(&input, true, &AtomicBool::new(false));
        let elapsed = start.elapsed().as_millis();
        if let Ok(boxes) = result {
            match detect_board(Color::White, &boxes.unwrap_or_default()) {
                Ok(board) => {
                    let detected = board.fen.split_whitespace().next().unwrap();
                    let expected = col[6];
                    let correct = squares(detected)
                        .into_iter()
                        .zip(squares(expected))
                        .filter(|(a, b)| a == b)
                        .count();
                    let (dx, dy, ds) = (
                        (board.geometry.x - col[3].parse::<f64>().unwrap()).abs(),
                        (board.geometry.y - col[4].parse::<f64>().unwrap()).abs(),
                        (board.geometry.square_size * 8.0 - col[5].parse::<f64>().unwrap()).abs(),
                    );
                    println!("{label}\t{}\tboard\t{correct}/64\t{dx:.2}\t{dy:.2}\t{ds:.2}\t{elapsed}\t{}", col[7], reader.inference_count);
                }
                Err(err) => println!(
                    "{label}\t{}\t{}\t-\t-\t-\t-\t{elapsed}\t{}",
                    col[7],
                    err.code(),
                    reader.inference_count
                ),
            }
        } else {
            println!(
                "{label}\t{}\tinference_error\t-\t-\t-\t-\t{elapsed}\t{}",
                col[7], reader.inference_count
            );
        }
    }
}
