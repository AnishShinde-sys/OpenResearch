use crate::backend::{LaunchSpec, RunSpec};
use system::error::{anyhow, Result};

const TINKER_TIME_LIMIT_SECONDS: u64 = 4 * 60 * 60;

pub fn launch_spec(spec: &RunSpec, kind: &str) -> Result<LaunchSpec> {
    let backend = kind.trim_end_matches("_job");
    if spec.flavor.is_some() {
        return Err(anyhow!("--backend {backend} does not take --flavor."));
    }
    if spec.image.is_some() {
        return Err(anyhow!(
            "--image doesn't apply to --backend {backend} — the controller uses this machine's own environment."
        ));
    }
    let timeout_seconds = match &spec.timeout {
        Some(timeout) => Some(crate::jobs::huggingface::parse_timeout(timeout)?),
        None => (backend == "tinker").then_some(TINKER_TIME_LIMIT_SECONDS),
    };
    Ok(LaunchSpec {
        kind: kind.into(),
        target: None,
        options: match timeout_seconds {
            Some(seconds) => serde_json::json!({ "timeout_seconds": seconds }),
            None => serde_json::json!({}),
        },
    })
}
