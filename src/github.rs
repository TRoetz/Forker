use serde::Deserialize;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Deserialize)]
pub struct RepoInfo {
    pub full_name: String,
    #[serde(default)]
    pub html_url: Option<String>,
}

#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GitHub API {}: {}", self.status, self.message)
    }
}

impl std::error::Error for ApiError {}

#[derive(Debug)]
pub enum ForkOutcome {
    AlreadyExists,
    Created(RepoInfo),
    /// Poll timed out; the fork may still appear server-side.
    Pending,
}

pub struct Github {
    token: String,
    base_url: String,
    agent: ureq::Agent,
    fork_timeout: Duration,
    poll_interval: Duration,
}

impl Github {
    pub fn new(
        token: String,
        base_url: String,
        fork_timeout: Duration,
        poll_interval: Duration,
    ) -> Self {
        let agent = ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                // do_req inspects status itself (404 = "not forked yet");
                // ureq 3 otherwise turns 4xx/5xx into Err.
                .http_status_as_error(false)
                .user_agent("forker/0.1.0")
                .build(),
        );
        Self {
            token,
            base_url: base_url.trim_end_matches('/').to_string(),
            agent,
            fork_timeout,
            poll_interval,
        }
    }

    /// `GET /repos/{owner}/{repo}` — `Ok(None)` on 404.
    pub fn get_repo(&self, owner: &str, name: &str) -> Result<Option<RepoInfo>, ApiError> {
        let url = format!("{}/repos/{owner}/{name}", self.base_url);
        match self.do_req("GET", &url, None)? {
            (200, body) => Ok(Some(parse_repo(&body)?)),
            (404, _) => Ok(None),
            (status, body) => Err(error_from_body(status, &body)),
        }
    }

    /// `POST /repos/{owner}/{repo}/forks`, polling until the fork is visible
    /// (GitHub creates forks asynchronously and answers `202`).
    pub fn fork(
        &self,
        source_owner: &str,
        name: &str,
        target: &str,
    ) -> Result<ForkOutcome, ApiError> {
        if self.get_repo(target, name)?.is_some() {
            return Ok(ForkOutcome::AlreadyExists);
        }
        let url = format!("{}/repos/{source_owner}/{name}/forks", self.base_url);
        match self.do_req("POST", &url, Some(serde_json::json!({}))) {
            Ok((201, body)) => Ok(ForkOutcome::Created(parse_repo(&body)?)),
            Ok((202, _)) => match self.wait_for_fork(target, name)? {
                Some(repo) => Ok(ForkOutcome::Created(repo)),
                None => Ok(ForkOutcome::Pending),
            },
            Ok((status, body)) => Err(error_from_body(status, &body)),
            Err(e) => Err(e),
        }
    }

    fn wait_for_fork(&self, target: &str, name: &str) -> Result<Option<RepoInfo>, ApiError> {
        let deadline = std::time::Instant::now() + self.fork_timeout;
        loop {
            if let Some(repo) = self.get_repo(target, name)? {
                return Ok(Some(repo));
            }
            if std::time::Instant::now() >= deadline {
                return Ok(None);
            }
            std::thread::sleep(self.poll_interval);
        }
    }

    /// Raw request: returns `(status, body)` for every HTTP response,
    /// retrying rate-limited (403/429) responses up to 3 times.
    fn do_req(
        &self,
        method: &str,
        url: &str,
        json_body: Option<serde_json::Value>,
    ) -> Result<(u16, String), ApiError> {
        for attempt in 0..3 {
            let result = match (method, json_body.clone()) {
                ("GET", _) => self
                    .agent
                    .get(url)
                    .header("authorization", &format!("Bearer {}", self.token))
                    .header("accept", "application/vnd.github+json")
                    .header("x-github-api-version", "2022-11-28")
                    .call(),
                ("POST", body) => self
                    .agent
                    .post(url)
                    .header("authorization", &format!("Bearer {}", self.token))
                    .header("accept", "application/vnd.github+json")
                    .header("x-github-api-version", "2022-11-28")
                    .send_json(body.unwrap_or_default()),
                _ => {
                    return Err(ApiError {
                        status: 0,
                        message: format!("unsupported method {method}"),
                    })
                }
            };
            match result {
                Ok(mut resp) => {
                    let status = resp.status().as_u16();
                    let wait = is_rate_limited(resp.headers(), status).then(|| {
                        reset_wait(resp.headers()).unwrap_or(Duration::from_secs(2))
                    });
                    let body = resp.body_mut().read_to_string().unwrap_or_default();
                    if let Some(wait) = wait {
                        if attempt < 2 {
                            std::thread::sleep(wait);
                            continue;
                        }
                    }
                    return Ok((status, body));
                }
                Err(e) => {
                    if attempt < 2 {
                        std::thread::sleep(Duration::from_secs(2));
                        continue;
                    }
                    return Err(ApiError { status: 0, message: e.to_string() });
                }
            }
        }
        Err(ApiError { status: 0, message: "request failed after retries".into() })
    }
}

fn parse_repo(body: &str) -> Result<RepoInfo, ApiError> {
    serde_json::from_str(body).map_err(|e| ApiError {
        status: 0,
        message: format!("unparsable repo response: {e}"),
    })
}

fn error_from_body(status: u16, body: &str) -> ApiError {
    let message = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("message").and_then(|m| m.as_str().map(str::to_string)))
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| body.trim().to_string());
    ApiError { status, message }
}

fn is_rate_limited(headers: &ureq::http::header::HeaderMap, status: u16) -> bool {
    (status == 403 || status == 429)
        && headers
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            == Some("0")
}

/// Seconds until `x-ratelimit-reset` (epoch), capped at 65 s; `None` if absent.
fn reset_wait(headers: &ureq::http::header::HeaderMap) -> Option<Duration> {
    let reset: u64 = headers
        .get("x-ratelimit-reset")?
        .to_str()
        .ok()?
        .parse()
        .ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(Duration::from_secs(reset.saturating_sub(now).min(65)))
}
