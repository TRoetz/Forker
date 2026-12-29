use serde::Deserialize;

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
        write!(f, "Gitea API {}: {}", self.status, self.message)
    }
}

impl std::error::Error for ApiError {}

#[derive(Debug)]
pub enum CreateOutcome {
    AlreadyExists,
    Created(RepoInfo),
}

pub struct Gitea {
    token: String,
    base_url: String,
    agent: ureq::Agent,
}

impl Gitea {
    pub fn new(token: String, base_url: String) -> Self {
        let agent = ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                // do_req inspects status itself (404 = "does not exist yet").
                .http_status_as_error(false)
                .user_agent("forker/0.1.0")
                .build(),
        );
        Self {
            token,
            base_url: base_url.trim_end_matches('/').to_string(),
            agent,
        }
    }

    /// `GET /api/v1/repos/{owner}/{name}` — `Ok(None)` on 404.
    pub fn get_repo(&self, owner: &str, name: &str) -> Result<Option<RepoInfo>, ApiError> {
        let url = format!("{}/api/v1/repos/{owner}/{name}", self.base_url);
        match self.do_req("GET", &url, None)? {
            (200, body) => Ok(Some(parse_repo(&body)?)),
            (404, _) => Ok(None),
            (status, body) => Err(error_from_body(status, &body)),
        }
    }

    /// Create `owner/name` under the authenticated user
    /// (`POST /api/v1/user/repos`). Skips creation if it already exists.
    pub fn ensure_repo(&self, owner: &str, name: &str, private: bool) -> Result<CreateOutcome, ApiError> {
        if self.get_repo(owner, name)?.is_some() {
            return Ok(CreateOutcome::AlreadyExists);
        }
        let url = format!("{}/api/v1/user/repos", self.base_url);
        let payload = serde_json::json!({
            "name": name,
            "private": private,
            "auto_init": false,
        });
        match self.do_req("POST", &url, Some(payload)) {
            Ok((201, body)) => Ok(CreateOutcome::Created(parse_repo(&body)?)),
            Ok((status, body)) => Err(error_from_body(status, &body)),
            Err(e) => Err(e),
        }
    }

    fn do_req(
        &self,
        method: &str,
        url: &str,
        json_body: Option<serde_json::Value>,
    ) -> Result<(u16, String), ApiError> {
        let result = match (method, json_body) {
            ("GET", _) => self
                .agent
                .get(url)
                .header("authorization", &format!("token {}", self.token))
                .header("accept", "application/json")
                .call(),
            ("POST", body) => self
                .agent
                .post(url)
                .header("authorization", &format!("token {}", self.token))
                .header("accept", "application/json")
                .send_json(body.unwrap_or_default()),
            _ => {
                return Err(ApiError {
                    status: 0,
                    message: format!("unsupported method {method}"),
                })
            }
        };
        match result {
            Ok(mut resp) => Ok((resp.status().as_u16(), resp.body_mut().read_to_string().unwrap_or_default())),
            Err(e) => Err(ApiError { status: 0, message: e.to_string() }),
        }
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
