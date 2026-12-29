//! Tavily-style search client. Compiled into the default build, but the socket opens
//! only with the `tavily` feature.

use std::fmt;

use serde_json::{Value, json};

use super::{ClassifyError, SearchHit, SearchQuery, StoreSearch};

const ENDPOINT: &str = "https://api.tavily.com/search";

/// The API key stays in memory and is never written by this crate.
pub struct TavilySearch {
    api_key: String,
    endpoint: String,
}

impl fmt::Debug for TavilySearch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TavilySearch")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl TavilySearch {
    /// # Errors
    ///
    /// Returns [`ClassifyError::SearchNotConfigured`] when `TAVILY_API_KEY` is missing or blank.
    pub fn from_env() -> Result<Self, ClassifyError> {
        let key =
            std::env::var("TAVILY_API_KEY").map_err(|_| ClassifyError::SearchNotConfigured)?;
        Self::from_key(key, ENDPOINT)
    }

    /// # Errors
    ///
    /// Returns [`ClassifyError::SearchNotConfigured`] when the key or the endpoint is blank.
    pub fn from_key(
        api_key: impl Into<String>,
        endpoint: impl Into<String>,
    ) -> Result<Self, ClassifyError> {
        let api_key = api_key.into();
        let endpoint = endpoint.into();
        if api_key.trim().is_empty() || endpoint.trim().is_empty() {
            return Err(ClassifyError::SearchNotConfigured);
        }
        Ok(Self { api_key, endpoint })
    }

    #[must_use]
    pub fn request_body(&self, query: &SearchQuery) -> Value {
        json!({
            "api_key": self.api_key,
            "query": query.text,
            "search_depth": "basic",
            "max_results": 5,
            "include_answer": false,
        })
    }

    /// # Errors
    ///
    /// Returns [`ClassifyError::SearchFailed`] when the body is not a Tavily result list,
    /// and [`ClassifyError::NoResults`] when that list is empty.
    pub fn hits_from_response(body: &str) -> Result<Vec<SearchHit>, ClassifyError> {
        let value: Value = serde_json::from_str(body).map_err(|_| ClassifyError::SearchFailed)?;
        let Some(results) = value.get("results").and_then(Value::as_array) else {
            return Err(ClassifyError::SearchFailed);
        };
        let mut hits = Vec::new();
        for result in results {
            let title = text_at(result, "title");
            let url = text_at(result, "url");
            let snippet = {
                let content = text_at(result, "content");
                if content.is_empty() {
                    text_at(result, "snippet")
                } else {
                    content
                }
            };
            if title.is_empty() && url.is_empty() && snippet.is_empty() {
                continue;
            }
            hits.push(SearchHit {
                title,
                url,
                snippet,
            });
        }
        if hits.is_empty() {
            Err(ClassifyError::NoResults)
        } else {
            Ok(hits)
        }
    }
}

fn text_at(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

#[cfg(feature = "tavily")]
impl StoreSearch for TavilySearch {
    fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>, ClassifyError> {
        let body = self.request_body(query);
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(5))
            .timeout_read(std::time::Duration::from_secs(10))
            .build();
        let raw = agent
            .post(&self.endpoint)
            .set("Content-Type", "application/json")
            .send_string(&body.to_string())
            .map_err(|_| ClassifyError::SearchFailed)?
            .into_string()
            .map_err(|_| ClassifyError::SearchFailed)?;
        Self::hits_from_response(&raw)
    }
}

#[cfg(not(feature = "tavily"))]
impl StoreSearch for TavilySearch {
    fn search(&self, _query: &SearchQuery) -> Result<Vec<SearchHit>, ClassifyError> {
        Err(ClassifyError::SearchNotBuilt)
    }
}
