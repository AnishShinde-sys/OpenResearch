use system::error::{anyhow, bail, Result};

pub const API_KEY_ENV: &str = "TINKER_API_KEY";
pub const RESULT_FILE: &str = "post-training.json";
pub const CHECKPOINTS_FILE: &str = "checkpoints.json";
const SCORER: &str = include_str!("posttrain_score.py");
const SCORER_PACKAGE: &str = "'tinker-cookbook[math-rl]==0.9.0'";
pub const EVALUATION_SUITES: &[&str] = &[
    "gsm8k-v1",
    "math500",
    "ifeval",
    "ifbench",
    "mmlu_pro",
    "supergpqa",
];

pub fn scored_script(train: Option<&str>) -> String {
    let train = train.map_or_else(String::new, |train| {
        format!("(\n{train}\n)\ncode=$?\n[ \"$code\" -eq 0 ] || exit \"$code\"\n")
    });
    format!(
        "{{\n{train}uv run --no-config --no-project --isolated --python 3.12 --with {SCORER_PACKAGE} python -I - <<'ORX_SCORER'\n{SCORER}\nORX_SCORER\nexit $?\n}}\n"
    )
}
const BASE_URL: &str = "https://tinker.thinkingmachines.dev/services/tinker-prod";

fn endpoint(path: &str) -> String {
    let base = std::env::var("TINKER_BASE_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| BASE_URL.into());
    format!("{}/api/v1/{path}", base.trim().trim_end_matches('/'))
}

fn client() -> Result<reqwest::Client> {
    Ok(system::net::remote_client()
        .timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

fn key_header(key: &str) -> Result<reqwest::header::HeaderValue> {
    let mut header = reqwest::header::HeaderValue::from_str(key)
        .map_err(|_| anyhow!("Invalid Tinker API key."))?;
    header.set_sensitive(true);
    Ok(header)
}

fn model_family(model: &str) -> &str {
    model.split(':').next().unwrap_or(model)
}

pub async fn verify_checkpoint(path: &str, base_model: &str) -> Result<()> {
    if !path.starts_with("tinker://") || !path.contains("/weights/") {
        bail!("{path} is not a resumable Tinker checkpoint. Save one with save_state.");
    }
    let response = client()?
        .post(endpoint("weights_info"))
        .header("X-API-Key", key_header(&resolve_api_key()?)?)
        .json(&serde_json::json!({ "tinker_path": path }))
        .send()
        .await
        .map_err(|_| anyhow!("Could not reach Tinker to check {path}. Try again."))?;
    match response.status().as_u16() {
        200 => {}
        401 => bail!("Tinker rejected TINKER_API_KEY, so {path} could not be checked."),
        402 => bail!("Tinker needs billing set up before {path} can be checked."),
        404 => bail!("Tinker has no checkpoint at {path}. It may have expired or been deleted."),
        status => bail!("Could not check {path} with Tinker (HTTP {status}). Try again."),
    }
    #[derive(serde::Deserialize)]
    struct WeightsInfo {
        base_model: String,
    }
    let info: WeightsInfo = response
        .json()
        .await
        .map_err(|_| anyhow!("Tinker returned an unexpected response for {path}. Try again."))?;
    if model_family(&info.base_model) != model_family(base_model) {
        bail!(
            "{path} was trained from {}, not this experiment's {base_model}.",
            info.base_model
        );
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum KeyStatus {
    Missing,
    Valid,
    Invalid,
    BillingRequired,
}

fn key_status(status: reqwest::StatusCode) -> Result<KeyStatus> {
    match status.as_u16() {
        200 => Ok(KeyStatus::Valid),
        401 => Ok(KeyStatus::Invalid),
        402 => Ok(KeyStatus::BillingRequired),
        403 => Err(anyhow!(
            "Tinker denied access for this key. Check your account permissions."
        )),
        _ => Err(anyhow!(
            "Could not check the Tinker key (HTTP {}). Try again.",
            status.as_u16()
        )),
    }
}

pub async fn validate_api_key(key: &str) -> Result<KeyStatus> {
    let response = client()?
        .get(endpoint("get_server_capabilities"))
        .header("X-API-Key", key_header(key)?)
        .send()
        .await
        .map_err(|_| anyhow!("Could not reach Tinker to check the key. Try again."))?;
    let status = key_status(response.status())?;
    if status == KeyStatus::Valid {
        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|_| anyhow!("Tinker returned an unexpected response. Try again."))?;
        if !body
            .get("supported_models")
            .is_some_and(serde_json::Value::is_array)
        {
            return Err(anyhow!(
                "Tinker returned an unexpected response. Try again."
            ));
        }
    }
    Ok(status)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiKeySource {
    Env,
    OpenresearchEnv,
}

pub fn resolve_api_key() -> Result<String> {
    resolve_api_key_with_source().map(|(key, _)| key)
}

pub fn resolve_api_key_with_source() -> Result<(String, ApiKeySource)> {
    resolve(
        std::env::var(API_KEY_ENV).ok(),
        system::shell_env::synced_env_var(API_KEY_ENV),
    )
}

fn resolve(
    process_value: Option<String>,
    synced_value: Option<String>,
) -> Result<(String, ApiKeySource)> {
    if let Some(key) = process_value.filter(|value| !value.trim().is_empty()) {
        return Ok((key.trim().to_string(), ApiKeySource::Env));
    }
    if let Some(key) = synced_value.filter(|value| !value.trim().is_empty()) {
        return Ok((key.trim().to_string(), ApiKeySource::OpenresearchEnv));
    }
    Err(anyhow!(
        "Tinker requires a non-empty TINKER_API_KEY in the process environment or Settings → Environment."
    ))
}
