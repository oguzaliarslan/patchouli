//! Shared HTTP helpers for sources that read a manga website directly
//! (MangaKatana, Atsumaru): fetching pages and images with a `Referer`.

use reqwest::Client;
use reqwest::header::{CONTENT_TYPE, REFERER, USER_AGENT};
use serde::de::DeserializeOwned;

use super::DEFAULT_USER_AGENT;
use crate::error::{MangaError, Result};
use crate::model::{PageData, PageDescriptor};

/// GETs `url` and returns the response body as text.
pub(crate) async fn get_text(client: &Client, url: &str, referer: Option<&str>) -> Result<String> {
    let mut req = client.get(url).header(USER_AGENT, DEFAULT_USER_AGENT);
    if let Some(referer) = referer {
        req = req.header(REFERER, referer);
    }
    Ok(req.send().await?.error_for_status()?.text().await?)
}

/// GETs `url` and parses the JSON body.
pub(crate) async fn get_json<T: DeserializeOwned>(
    client: &Client,
    url: &str,
    query: &[(&str, &str)],
) -> Result<T> {
    let resp = client
        .get(url)
        .header(USER_AGENT, DEFAULT_USER_AGENT)
        .query(query)
        .send()
        .await?
        .error_for_status()?;
    Ok(resp.json().await?)
}

/// Downloads a page image. Image hosts that check hotlinking get `referer`.
pub(crate) async fn fetch_image(
    client: &Client,
    source_name: &str,
    page: &PageDescriptor,
    referer: &str,
) -> Result<PageData> {
    let url = page.url.as_deref().ok_or_else(|| MangaError::Source {
        source_name: source_name.to_owned(),
        message: format!("page {} has no image URL", page.index),
    })?;
    let resp = client
        .get(url)
        .header(USER_AGENT, DEFAULT_USER_AGENT)
        .header(REFERER, referer)
        .send()
        .await?
        .error_for_status()?;
    // Some hosts answer `application/octet-stream`; the decoder sniffs the bytes.
    let mime_type = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.starts_with("image/"))
        .map(ToString::to_string)
        .or_else(|| page.mime_type.clone());
    Ok(PageData {
        index: page.index,
        bytes: resp.bytes().await?.to_vec(),
        mime_type,
    })
}

/// The leading number of a chapter title: `"Chapter 12.5: Title"` → `12.5`.
pub(crate) fn chapter_number(title: &str) -> Option<f32> {
    let lower = title.to_ascii_lowercase();
    let rest = lower
        .find("chapter")
        .map(|i| &lower[i + "chapter".len()..])
        .or_else(|| lower.find("ch.").map(|i| &lower[i + 3..]))?;
    let digits: String = rest
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    digits.trim_end_matches('.').parse().ok()
}

#[cfg(test)]
mod tests {
    use super::chapter_number;

    #[test]
    fn chapter_numbers() {
        assert_eq!(chapter_number("Chapter 12"), Some(12.0));
        assert_eq!(chapter_number("Chapter 12.5: A title"), Some(12.5));
        assert_eq!(chapter_number("Vol.2 Chapter 7"), Some(7.0));
        assert_eq!(chapter_number("Ch. 3 - Start"), Some(3.0));
        assert_eq!(chapter_number("Oneshot"), None);
    }
}
