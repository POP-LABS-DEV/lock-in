use std::num::NonZeroUsize;
use std::path::Path;

use ndarray::{ArrayD, ArrayViewD};
use ort::execution_providers::XNNPACKExecutionProvider;
use ort::session::Session;
use ort::session::builder::{GraphOptimizationLevel, SessionBuilder};
use ort::value::Tensor;

use crate::error::VisionError;

/// XNNPACK runs the conv-heavy nodes. One thread: screen check trades throughput for battery,
/// and a missing XNNPACK build falls back to the CPU provider inside `with_execution_providers`.
const XNN_THREADS: NonZeroUsize = NonZeroUsize::new(1).unwrap();

pub(crate) struct Model {
    session: Session,
}

impl Model {
    pub(crate) fn open(path: &Path, name: &str) -> Result<Self, VisionError> {
        let session = configured(name)?
            .commit_from_file(path)
            .map_err(|err| VisionError::session(name, &err))?;
        Ok(Self { session })
    }

    pub(crate) fn open_from_memory(model_id: &str, bytes: &[u8]) -> Result<Self, VisionError> {
        let session = configured(model_id)?
            .commit_from_memory(bytes)
            .map_err(|err| VisionError::session(model_id, &err))?;
        Ok(Self { session })
    }

    pub(crate) fn input_names(&self) -> Vec<String> {
        self.session
            .inputs
            .iter()
            .map(|input| input.name.clone())
            .collect()
    }

    pub(crate) fn infer_f32(
        &mut self,
        name: &str,
        feeds: &[(&str, ArrayViewD<'_, f32>)],
    ) -> Result<ArrayD<f32>, VisionError> {
        let mut named = Vec::with_capacity(feeds.len());
        for (input, view) in feeds {
            let tensor = Tensor::from_array(view.to_owned())
                .map_err(|err| VisionError::session(name, &err))?;
            named.push(((*input).to_owned(), tensor));
        }
        let outputs = self
            .session
            .run(named)
            .map_err(|err| VisionError::session(name, &err))?;
        extract_f32(&outputs, name)
    }

    pub(crate) fn infer_i64(
        &mut self,
        name: &str,
        feeds: &[(&str, ArrayViewD<'_, i64>)],
    ) -> Result<ArrayD<f32>, VisionError> {
        let mut named = Vec::with_capacity(feeds.len());
        for (input, view) in feeds {
            let tensor = Tensor::from_array(view.to_owned())
                .map_err(|err| VisionError::session(name, &err))?;
            named.push(((*input).to_owned(), tensor));
        }
        let outputs = self
            .session
            .run(named)
            .map_err(|err| VisionError::session(name, &err))?;
        extract_f32(&outputs, name)
    }
}

fn configured(name: &str) -> Result<SessionBuilder, VisionError> {
    Session::builder()
        .map_err(|err| VisionError::session(name, &err))?
        .with_intra_threads(1)
        .map_err(|err| VisionError::session(name, &err))?
        .with_inter_threads(1)
        .map_err(|err| VisionError::session(name, &err))?
        // The CPU provider spins while idle. Screen check runs one frame at a time.
        .with_intra_op_spinning(false)
        .map_err(|err| VisionError::session(name, &err))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|err| VisionError::session(name, &err))?
        .with_execution_providers([XNNPACKExecutionProvider::default()
            .with_intra_op_num_threads(XNN_THREADS)
            .build()])
        .map_err(|err| VisionError::session(name, &err))
}

/// The two specialist sessions run together. Each session is capped at one intra-op thread.
pub(crate) fn nsfw_pair(
    falcons: &mut Model,
    five: &mut Model,
    falcons_name: &str,
    five_name: &str,
    left: &ndarray::Array4<f32>,
    right: &ndarray::Array4<f32>,
) -> Result<(Vec<f32>, Vec<f32>), VisionError> {
    std::thread::scope(|scope| {
        let right_handle = scope.spawn(|| row(five, five_name, right));
        let left_row = row(falcons, falcons_name, left)?;
        let right_row = right_handle.join().map_err(|_| VisionError::Worker)??;
        Ok((left_row, right_row))
    })
}

fn row(
    model: &mut Model,
    name: &str,
    tensor: &ndarray::Array4<f32>,
) -> Result<Vec<f32>, VisionError> {
    let input = model
        .input_names()
        .into_iter()
        .next()
        .unwrap_or_else(|| "pixel_values".to_owned());
    let output = model.infer_f32(name, &[(&input, tensor.view().into_dyn())])?;
    Ok(first_row(&output))
}

pub(crate) fn first_row(output: &ArrayD<f32>) -> Vec<f32> {
    let width = output.shape().last().copied().unwrap_or(0);
    if output.ndim() <= 2 {
        return output
            .iter()
            .copied()
            .take(width.max(output.len()))
            .collect();
    }
    output.iter().copied().take(width).collect()
}

fn extract_f32(
    outputs: &ort::session::SessionOutputs<'_>,
    name: &str,
) -> Result<ArrayD<f32>, VisionError> {
    let key = if outputs.keys().any(|name| name == "pooler_output") {
        "pooler_output".to_owned()
    } else {
        outputs.keys().next().unwrap_or("").to_owned()
    };
    let value = outputs
        .get(key.as_str())
        .ok_or_else(|| VisionError::session(name, "session returned no outputs"))?;
    if let Ok(view) = value.try_extract_array::<f32>() {
        return Ok(view.to_owned());
    }
    let view = value
        .try_extract_array::<half::f16>()
        .map_err(|err| VisionError::session(name, &err))?;
    Ok(view.mapv(half::f16::to_f32))
}
