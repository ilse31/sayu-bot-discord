use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::{de::DeserializeOwned, Serialize};

static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .build()
        .expect("build feature worker client")
});

pub(crate) async fn call<T: DeserializeOwned>(
    endpoint: &str,
    body: &impl Serialize,
) -> Result<Option<T>> {
    let Ok(base) = std::env::var("FEATURES_URL") else {
        return Ok(None);
    };
    let url = reqwest::Url::parse(&base)
        .context("invalid FEATURES_URL")?
        .join(endpoint)?;
    let response = match CLIENT
        .post(url)
        .timeout(Duration::from_secs(40))
        .json(body)
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) if error.is_connect() => {
            tracing::warn!(%error, endpoint, "feature worker unavailable, using local provider");
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    let status = response.status();
    if !status.is_success() {
        let message = response.text().await.unwrap_or_default();
        bail!("feature worker ({endpoint}) returned {status}: {message}");
    }
    Ok(Some(response.json().await?))
}
