//! A private Ollama source for the inquiry client's `urn:llm:embed` contract.

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use ikigai_core::{
    Description, Endpoint, Error, Invocation, Iri, ReprType, Representation, Result, Verb,
};
use ikigai_inquiry::funnel::Embedding;
use ikigai_inquiry::policy::DEFAULT_EMBED_MODEL;
use serde_json::{json, Value};
use url::Url;

/// The optional base URL of the local Ollama service.
pub const EMBED_ENDPOINT_KEY: &str = "gonk.inquiry.embed.endpoint";
/// The optional model at that endpoint, defaulting to `embeddinggemma`.
pub const EMBED_MODEL_KEY: &str = "gonk.inquiry.embed.model";
/// How long one embedding may take in all: the `/api/tags` lookup and the `/api/embed` call
/// together, so an action's page waits no longer than this for Ollama.
const EMBED_LIMIT: Duration = Duration::from_secs(15);

#[derive(Debug, PartialEq, Eq)]
pub struct EmbedConfig {
    endpoint: Url,
    model: String,
}

impl EmbedConfig {
    pub(crate) fn parse(
        endpoints: &[String],
        models: &[String],
        has_owner: bool,
    ) -> std::result::Result<Option<Self>, String> {
        let endpoint = match endpoints {
            [] if models.is_empty() => return Ok(None),
            [] => return Err(format!("{EMBED_MODEL_KEY} needs {EMBED_ENDPOINT_KEY}")),
            [endpoint] => endpoint,
            _ => {
                return Err(format!(
                    "{EMBED_ENDPOINT_KEY} is given {} times",
                    endpoints.len()
                ))
            }
        };
        if !has_owner {
            return Err(format!("{EMBED_ENDPOINT_KEY} needs {}", super::KEY));
        }
        let endpoint = Url::parse(endpoint)
            .ok()
            .filter(|url| {
                matches!(url.scheme(), "http" | "https")
                    && url.host().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
            })
            .ok_or_else(|| {
                format!(
                    "{EMBED_ENDPOINT_KEY} needs an HTTP(S) base URL without credentials, \
                     a query or a fragment"
                )
            })?;
        let model = match models {
            [] => DEFAULT_EMBED_MODEL,
            [model] if !model.is_empty() && !model.chars().any(char::is_whitespace) => model,
            [_] => return Err(format!("{EMBED_MODEL_KEY} needs one nonempty model name")),
            _ => return Err(format!("{EMBED_MODEL_KEY} is given {} times", models.len())),
        };
        Ok(Some(Self {
            endpoint,
            model: model.to_string(),
        }))
    }

    /// Build the source without making a network request. Confirm as spam and Spam on a held
    /// inquiry use it.
    pub fn ollama(&self) -> (String, Arc<dyn Embedder>) {
        let base = self.endpoint.as_str().trim_end_matches('/');
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(EMBED_LIMIT))
            .build()
            .into();
        (
            self.model.clone(),
            Arc::new(Ollama {
                agent,
                tags: format!("{base}/api/tags"),
                embed: format!("{base}/api/embed"),
            }),
        )
    }
}

/// A local model that can give an embedding and identify the weights that made it.
#[async_trait]
pub trait Embedder: Send + Sync {
    /// Embed the raw text. Error messages go to stderr and must not include inquiry text.
    async fn embed(&self, model: &str, text: &str) -> std::result::Result<Embedding, String>;
}

#[derive(Clone)]
struct Ollama {
    agent: ureq::Agent,
    tags: String,
    embed: String,
}

#[async_trait]
impl Embedder for Ollama {
    async fn embed(&self, model: &str, text: &str) -> std::result::Result<Embedding, String> {
        let ollama = self.clone();
        let model = model.to_string();
        let text = text.to_string();
        tokio::task::spawn_blocking(move || ollama.request_embedding(&model, &text))
            .await
            .map_err(|e| format!("Ollama worker did not complete: {e}"))?
    }
}

impl Ollama {
    fn request_embedding(&self, model: &str, text: &str) -> std::result::Result<Embedding, String> {
        // Ollama's embed response has no digest. Look up the installed weights, as the
        // holding stage's Ollama backend does. The digest is not a hash of the input.
        // One deadline for both requests (ledger #4944): the second gets what the first left.
        let deadline = Instant::now() + EMBED_LIMIT;
        let left = |path: &str| {
            Some(deadline.saturating_duration_since(Instant::now()))
                .filter(|left| !left.is_zero())
                .ok_or_else(|| {
                    format!(
                        "Ollama {path} not sent: the {} seconds for one embedding had passed",
                        EMBED_LIMIT.as_secs()
                    )
                })
        };
        let listing = read_json(
            "/api/tags",
            self.agent
                .get(&self.tags)
                .config()
                .timeout_global(Some(left("/api/tags")?))
                .build()
                .call(),
        )?;
        let (model, digest) = installed(&listing, model)?;
        let payload = json!({ "model": model, "input": text }).to_string();
        let answer = read_json(
            "/api/embed",
            self.agent
                .post(&self.embed)
                .config()
                .timeout_global(Some(left("/api/embed")?))
                .build()
                .header("Content-Type", "application/json")
                .send(payload.as_bytes()),
        )?;
        let vector = single_vector(&answer)
            .ok_or_else(|| "Ollama /api/embed answered no single finite vector".to_string())?;
        Ok(Embedding {
            model: model.into(),
            digest: digest.into(),
            vector,
        })
    }
}

fn installed<'a>(
    listing: &'a Value,
    model: &str,
) -> std::result::Result<(&'a str, &'a str), String> {
    let tagged = format!("{model}:latest");
    let has_tag = model
        .rsplit('/')
        .next()
        .is_some_and(|name| name.contains(':'));
    let (name, entry) = listing["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let name = entry["name"].as_str().or_else(|| entry["model"].as_str())?;
            Some((name, entry))
        })
        .find(|(name, _)| *name == model || (!has_tag && *name == tagged))
        .ok_or_else(|| format!("Ollama /api/tags does not list model `{model}`"))?;
    let digest = entry["digest"]
        .as_str()
        .filter(|digest| !digest.trim().is_empty())
        .ok_or_else(|| format!("Ollama /api/tags lists `{name}` without a digest"))?;
    Ok((name, digest))
}

fn single_vector(answer: &Value) -> Option<Vec<f32>> {
    let [vector] = answer["embeddings"].as_array()?.as_slice() else {
        return None;
    };
    let vector = vector.as_array()?;
    if vector.is_empty() {
        return None;
    }
    vector
        .iter()
        .map(|x| x.as_f64().map(|x| x as f32).filter(|x| x.is_finite()))
        .collect()
}

fn read_json(
    path: &str,
    reply: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> std::result::Result<Value, String> {
    let mut reply = reply.map_err(|e| format!("Ollama {path} failed: {e}"))?;
    if !reply.status().is_success() {
        return Err(format!("Ollama {path} answered {}", reply.status()));
    }
    let bytes = reply
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("could not read Ollama {path}: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|_| format!("Ollama {path} did not answer JSON"))
}

pub(super) const SOURCE: &str = "urn:llm:embed";
// A local-only signal that Confirm as spam or held Spam stopped in its embedding step, before
// any write.
const FALLBACK: &str = "urn:iki:gonk:inquiry:embedding-failed";

pub(super) fn is_failure(error: &Error) -> bool {
    matches!(error, Error::Unresolved(iri) if iri.as_str() == FALLBACK)
}

pub(super) struct Source(pub Arc<dyn Embedder>);

#[async_trait]
impl Endpoint for Source {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let model = inv.inline_str("model")?;
        let text = inv.inline_str("text")?;
        let embedding = match self.0.embed(model, text).await {
            Ok(embedding)
                if !embedding.vector.is_empty()
                    && embedding.vector.iter().all(|x| x.is_finite())
                    && !embedding.model.trim().is_empty()
                    && !embedding.digest.trim().is_empty() =>
            {
                embedding
            }
            Ok(_) => {
                return Err(failed(
                    "the embedder answered no usable vector, model and digest",
                ))
            }
            Err(err) => return Err(failed(&err)),
        };
        let body = json!({
            "vector": embedding.vector,
            "model": embedding.model,
            "digest": embedding.digest,
        });
        Ok(Representation::new(
            ReprType::new("application/json"),
            body.to_string().into_bytes(),
        )
        .with_expiry(ikigai_core::Expiry::Always))
    }

    fn name(&self) -> &str {
        "gonk-inquiry-embed"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("Embed inquiry text")
            .summary("Compute a vector for a spam example with the local embedding service.")
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(crate::web::arg("model", "The embedding model to use."))
            .input(crate::web::arg("text", "The text to embed."))
            .output("application/json")
    }
}

fn failed(detail: &str) -> Error {
    eprintln!(
        "gonk inquiry: embedding failed ({detail}); saving the spam example without a vector"
    );
    Error::Unresolved(Iri::parse(FALLBACK).expect("a fixed IRI"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedding_config_is_optional_and_defaults_only_the_model() {
        let endpoint = ["http://127.0.0.1:11434".into()];
        let model = ["embeddinggemma:latest".into()];
        assert!(EmbedConfig::parse(&[], &[], true).unwrap().is_none());
        assert_eq!(
            EmbedConfig::parse(&endpoint, &[], true)
                .unwrap()
                .unwrap()
                .model,
            "embeddinggemma"
        );
        let config = EmbedConfig::parse(&endpoint, &model, true)
            .unwrap()
            .unwrap();
        assert_eq!(config.endpoint.as_str(), "http://127.0.0.1:11434/");
        assert_eq!(config.model, "embeddinggemma:latest");

        assert!(EmbedConfig::parse(&[], &model, true).is_err());
        assert!(EmbedConfig::parse(&endpoint, &model, false).is_err());
        assert!(
            EmbedConfig::parse(&[endpoint[0].clone(), endpoint[0].clone()], &model, true).is_err()
        );
        assert!(
            EmbedConfig::parse(&endpoint, &[model[0].clone(), model[0].clone()], true).is_err()
        );
        assert!(EmbedConfig::parse(&endpoint, &[String::new()], true).is_err());
        for bad in [
            "localhost:11434",
            "file:///tmp/ollama",
            "http://user:pass@localhost",
            "http://localhost?query",
            "http://localhost#fragment",
        ] {
            let Err(error) = EmbedConfig::parse(&[bad.into()], &[], true) else {
                panic!("invalid endpoint must be rejected: {bad}");
            };
            assert!(
                error.contains("credentials, a query or a fragment"),
                "{bad}: {error}"
            );
        }
    }

    #[test]
    fn ollama_answers_must_identify_installed_weights_and_hold_one_finite_vector() {
        let listing = json!({"models": [
            {"model": "embeddinggemma:latest", "digest": "abc123"},
            {"name": "embeddinggemma:other"}
        ]});
        assert_eq!(
            installed(&listing, "embeddinggemma").unwrap(),
            ("embeddinggemma:latest", "abc123")
        );
        assert!(installed(&listing, "embeddinggemma:other").is_err());
        assert!(installed(&listing, "missing").is_err());
        assert_eq!(
            single_vector(&json!({"embeddings": [[0.75, -0.25]]})),
            Some(vec![0.75, -0.25])
        );
        for invalid in [
            json!([[]]),
            json!([[1e100]]),
            json!([[1], [2]]),
            json!([["1"]]),
        ] {
            assert_eq!(single_vector(&json!({"embeddings": invalid})), None);
        }
    }
}
