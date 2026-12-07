use super::{decode_boxes, preprocess_image, Predictor, RgbFrame};
use chesspilot_core::detection::Detection;
use ort::{
    session::Session,
    tensor::TensorElementType,
    value::{Tensor, ValueType},
};
use std::path::Path;

pub struct OnnxPredictor {
    session: Session,
}
impl OnnxPredictor {
    pub fn load(model: &Path, runtime: &Path) -> Result<Self, String> {
        // Android's detector runs alongside the capture and rendering threads.
        // Idle ORT workers should park rather than polling the shared CPU.
        let allow_worker_spinning = !cfg!(target_os = "android");
        let session =
            crate::onnx_runtime::load_session(model, runtime, None, allow_worker_spinning)?;
        log::info!(target:"vision", "recognition_ort_worker_spinning={allow_worker_spinning}");
        if session.inputs.len() != 1 || session.outputs.len() != 1 {
            return Err("Expected one model input and output".into());
        }
        if !matches!(&session.inputs[0].input_type,ValueType::Tensor{ty:TensorElementType::Float32,dimensions,..} if dimensions==&[1,3,640,640])
            || !matches!(&session.outputs[0].output_type,ValueType::Tensor{ty:TensorElementType::Float32,dimensions,..} if dimensions==&[1,300,6])
        {
            return Err("Model must use f32 input [1,3,640,640] and output [1,300,6]".into());
        }
        Ok(Self { session })
    }
}
impl Predictor for OnnxPredictor {
    fn predict(&mut self, frame: &RgbFrame) -> Result<Vec<Detection>, String> {
        let started = std::time::Instant::now();
        let (data, transform) = preprocess_image(frame)?;
        let tensor = Tensor::from_array(([1usize, 3, 640, 640], data.into_boxed_slice()))
            .map_err(|e| e.to_string())?;
        let inputs = ort::inputs![tensor].map_err(|e| e.to_string())?;
        let preprocessed = started.elapsed();
        let inferring = std::time::Instant::now();
        let outputs = self.session.run(inputs).map_err(|e| e.to_string())?;
        let inference = inferring.elapsed();
        let (shape, rows) = outputs[0]
            .try_extract_raw_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        let decoded = decode_boxes(rows, shape, transform)?;
        log::debug!(target:"vision", "predict width={} height={} preprocessing_ms={} inference_ms={} total_ms={}",
            frame.width(), frame.height(), preprocessed.as_millis(), inference.as_millis(), started.elapsed().as_millis());
        Ok(decoded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires CHESSPILOT_MODEL and CHESSPILOT_ORT native runtime"]
    fn parking_workers_preserves_real_board_detection() {
        let model = std::path::PathBuf::from(std::env::var_os("CHESSPILOT_MODEL").unwrap());
        let runtime = std::path::PathBuf::from(std::env::var_os("CHESSPILOT_ORT").unwrap());
        let frame = include_bytes!("../../tests/fixtures/vision/demo.rgb");
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/vision/reference.json"))
                .unwrap();
        let size = manifest["source"].as_array().unwrap();
        let shape = |index: usize| size[index].as_u64().unwrap() as usize;
        let frame = RgbFrame::new(shape(0), shape(1), frame.to_vec()).unwrap();
        let predict = |allow_worker_spinning| {
            let mut detector = OnnxPredictor {
                session: crate::onnx_runtime::load_session(
                    &model,
                    &runtime,
                    Some(2),
                    allow_worker_spinning,
                )
                .unwrap(),
            };
            detector.predict(&frame).unwrap()
        };
        let spinning = predict(true);
        let parked = predict(false);
        assert!(!spinning.is_empty(), "use the pictured-board fixture");
        assert_eq!(spinning.len(), parked.len());
        for (a, b) in spinning.iter().zip(parked) {
            assert_eq!(
                (a.class_id, a.x, a.y, a.width, a.height, a.confidence),
                (b.class_id, b.x, b.y, b.width, b.height, b.confidence),
            );
        }
    }
}
