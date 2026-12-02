use crate::{config, secrets};
use reqwest::Url;
use serde::Serialize;
use std::sync::Mutex;

static SAVE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    url: Option<String>,
    has_key: bool,
    managed_by_env: bool,
}

pub fn parse_url(value: &str) -> Result<Url, String> {
    let invalid = || {
        "Enter an HTTP or HTTPS OpenAI-compatible API URL without credentials, a query, or a fragment.".to_string()
    };
    let value = value.trim();
    let mut url = Url::parse(value).map_err(|_| invalid())?;
    if value.len() > 1024
        || !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    let path = url.path().trim_end_matches('/');
    let path = if path.ends_with("/chat/completions") {
        path.to_string()
    } else {
        format!("{path}/chat/completions")
    };
    url.set_path(&path);
    Ok(url)
}

fn env_settings() -> Option<(String, Option<String>)> {
    if let Ok(url) = std::env::var(secrets::CUSTOM_AI_URL) {
        if !url.trim().is_empty() {
            let key = std::env::var(secrets::CUSTOM_AI_API_KEY).ok();
            return Some((url, key));
        }
    }
    secrets::custom_ai_env_file()
}

pub fn is_configured() -> bool {
    config::get().custom_ai_url.is_some() || env_settings().is_some()
}

pub fn settings() -> Settings {
    if let Some((url, key)) = env_settings() {
        return Settings {
            url: Some(url),
            has_key: key.is_some_and(|key| !key.trim().is_empty()),
            managed_by_env: true,
        };
    }
    let url = config::get().custom_ai_url;
    let has_key = url
        .as_deref()
        .is_some_and(|url| secrets::custom_ai_key(url).is_some());
    Settings {
        url,
        has_key,
        managed_by_env: false,
    }
}

pub fn endpoint() -> Result<(Url, Option<String>), String> {
    if let Some((url, key)) = env_settings() {
        let key = key
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty());
        return Ok((parse_url(&url)?, key));
    }
    let url = config::get().custom_ai_url.ok_or_else(|| {
        "Set the Custom AI endpoint in Tailrmade Companion Settings or with CUSTOM_AI_URL in .env.".to_string()
    })?;
    Ok((parse_url(&url)?, secrets::custom_ai_key(&url)))
}

pub fn save(url: &str, api_key: &str) -> Result<(), String> {
    let _guard = SAVE_LOCK.lock().unwrap();
    if env_settings().is_some() {
        return Err(
            "Edit CUSTOM_AI_URL in the environment or .env to change this endpoint.".into(),
        );
    }
    let url = (!url.trim().is_empty())
        .then(|| parse_url(url).map(|url| url.to_string()))
        .transpose()?;
    let old_url = config::get().custom_ai_url;
    let api_key = api_key.trim();
    if !api_key.is_empty() {
        let url = url
            .as_deref()
            .ok_or("Enter an endpoint URL before saving its API key.")?;
        secrets::set_custom_ai_key(url, api_key)?;
    }
    if old_url == url {
        return Ok(());
    }
    config::update(|config| config.custom_ai_url = url).map_err(|error| error.to_string())?;
    if let Some(old_url) = old_url {
        if let Err(error) = secrets::delete_custom_ai_key(&old_url) {
            tracing::warn!(%error, "Could not remove the previous Custom AI key");
        }
    }
    Ok(())
}

pub fn remove_key() -> Result<(), String> {
    let _guard = SAVE_LOCK.lock().unwrap();
    if env_settings().is_some() {
        return Err(
            "Remove CUSTOM_AI_API_KEY from the environment or .env to change this key.".into(),
        );
    }
    if let Some(url) = config::get().custom_ai_url {
        secrets::delete_custom_ai_key(&url)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_url;

    #[test]
    fn accepts_base_urls_and_full_completion_urls() {
        for url in [
            "http://localhost:11434/v1",
            "http://localhost:11434/v1/",
            "http://localhost:11434/v1/chat/completions",
        ] {
            assert_eq!(
                parse_url(url).unwrap().as_str(),
                "http://localhost:11434/v1/chat/completions"
            );
        }
        assert_eq!(
            parse_url("https://openrouter.ai/api/v1").unwrap().as_str(),
            "https://openrouter.ai/api/v1/chat/completions"
        );
    }

    #[test]
    fn rejects_invalid_urls_and_embedded_credentials() {
        for url in [
            "localhost:11434/v1",
            "file:///chat/completions",
            "https://user:password@example.com/v1",
            "https://example.com/v1?key=test",
        ] {
            assert!(parse_url(url).is_err(), "{url}");
        }
    }
}
