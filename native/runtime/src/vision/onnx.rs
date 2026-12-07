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
        let session = crate::onnx_runtime::load_session(model, runtime, None)?;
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
