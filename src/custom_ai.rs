use crate::{config, secrets};
use reqwest::Url;
use serde::Serialize;
use std::sync::Mutex;

static SETTINGS_LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    url: Option<String>,
    has_key: bool,
    uses_env_file: bool,
}

fn parse_url(value: &str) -> Result<Url, String> {
    let invalid = || {
        "Enter an HTTP or HTTPS OpenAI-compatible API URL without credentials, a query, or a fragment.".to_string()
    };
    let value = value.trim();
    let mut url = Url::parse(value).map_err(|_| invalid())?;
    if !matches!(url.scheme(), "http" | "https")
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

pub fn is_configured() -> bool {
    config::get().custom_ai_url.is_some() || secrets::custom_ai_env_file().is_some()
}

pub fn settings() -> Settings {
    let _guard = SETTINGS_LOCK.lock().unwrap();
    let url = config::get().custom_ai_url;
    let has_key = url
        .as_deref()
        .is_some_and(|url| secrets::custom_ai_key(url).is_some());
    Settings {
        uses_env_file: url.is_none() && secrets::custom_ai_env_file().is_some(),
        url,
        has_key,
    }
}

pub fn endpoint() -> Result<(Url, Option<String>), String> {
    let _guard = SETTINGS_LOCK.lock().unwrap();
    if let Some(url) = config::get().custom_ai_url {
        return Ok((parse_url(&url)?, secrets::custom_ai_key(&url)));
    }
    if let Some((url, key)) = secrets::custom_ai_env_file() {
        return Ok((parse_url(&url)?, key));
    }
    Err("Set the Custom AI endpoint in Companion Settings or with CUSTOM_AI_URL in .env.".into())
}

pub fn save(url: &str, api_key: &str) -> Result<(), String> {
    let _guard = SETTINGS_LOCK.lock().unwrap();
    let url = (!url.trim().is_empty())
        .then(|| parse_url(url).map(|url| url.to_string()))
        .transpose()?;
    let old_url = config::get().custom_ai_url;
    let api_key = api_key.trim();
    let key_url = if api_key.is_empty() {
        None
    } else {
        Some(
            url.as_deref()
                .ok_or("Enter an API URL before saving its key.")?,
        )
    };
    if let Some(key_url) = key_url {
        secrets::set_custom_ai_key(key_url, api_key)?;
    }
    if old_url == url {
        return Ok(());
    }
    if let Err(error) = config::update(|config| config.custom_ai_url = url.clone()) {
        if let Some(key_url) = key_url {
            delete_unused_key(key_url);
        }
        return Err(error.to_string());
    }
    if let Some(old_url) = old_url {
        delete_unused_key(&old_url);
    }
    Ok(())
}

fn delete_unused_key(url: &str) {
    if let Err(error) = secrets::delete_custom_ai_key(url) {
        tracing::warn!(%error, "Could not remove an unused Custom AI key");
    }
}

pub fn remove_key() -> Result<(), String> {
    let _guard = SETTINGS_LOCK.lock().unwrap();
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
