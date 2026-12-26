//! The configurator's request handling, kept free of sockets: [`respond`] maps a parsed [`Request`] and the server's
//! [`Site`] to a [`Response`].

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{Config, GeneralConfig};
use crate::env::Env;
use crate::input::Input;
use crate::render::{self, Mode};
use crate::settings::Opt;
use crate::state;
use crate::widgets::{self, CatalogEntry};

const PAGE: &str = include_str!("../../assets/configurator.html");
const SAMPLE_INPUT: &str = include_str!("../../assets/sample-input.json");
const TOKEN_HEADER: &str = "x-statusrail-token";

const HTML: &str = "text/html; charset=utf-8";
const JSON: &str = "application/json";

/// The page may only run its own inline script and style and talk to this server; nothing may frame it.
const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; \
    connect-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

#[derive(Debug)]
pub(super) struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    /// Names are lowercased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// Parses the request line and headers (everything before the body).
    pub fn parse_head(head: &str) -> Option<Self> {
        let mut lines = head.split("\r\n");
        let mut request_line = lines.next()?.split(' ');
        let (method, target) = (request_line.next()?, request_line.next()?);
        request_line
            .next()
            .filter(|version| version.starts_with("HTTP/1."))?;
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        Some(Self {
            method: method.to_owned(),
            path: path.to_owned(),
            query: query.to_owned(),
            headers,
            body: Vec::new(),
        })
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }

    /// The declared body length; `None` when the header is not a number.
    pub fn content_length(&self) -> Option<usize> {
        self.header("content-length")
            .map_or(Some(0), |length| length.parse().ok())
    }

    fn query_value(&self, key: &str) -> Option<&str> {
        self.query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value)
    }
}

#[derive(Debug)]
pub(super) struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
    /// The server exits after sending this response.
    pub quit: bool,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    error: &'a str,
}

impl Response {
    fn json(status: u16, body: &impl Serialize) -> Self {
        match serde_json::to_string(body) {
            Ok(body) => Self {
                status,
                content_type: JSON,
                body,
                quit: false,
            },
            Err(error) => Self::error(500, &error.to_string()),
        }
    }

    pub fn error(status: u16, message: &str) -> Self {
        Self {
            status,
            content_type: JSON,
            body: serde_json::to_string(&ErrorBody { error: message }).unwrap_or_default(),
            quit: false,
        }
    }

    /// The response as HTTP/1.1 bytes. Every response closes the connection and forbids caching.
    pub fn to_bytes(&self) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            408 => "Request Timeout",
            413 => "Content Too Large",
            422 => "Unprocessable Content",
            431 => "Request Header Fields Too Large",
            _ => "Internal Server Error",
        };
        format!(
            "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\
             Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
             Content-Security-Policy: {CONTENT_SECURITY_POLICY}\r\n\r\n{}",
            self.status,
            self.content_type,
            self.body.len(),
            self.body
        )
        .into_bytes()
    }
}

/// What the server knows for its whole lifetime.
#[derive(Debug)]
pub(super) struct Site {
    token: String,
    port: u16,
    env: Env,
    /// `env` with color forced on and the cache directory redirected, so previews never touch real state.
    preview_env: Env,
    sample: Input,
}

impl Site {
    pub fn new(env: &Env, port: u16, token: String, preview_cache_dir: PathBuf) -> Self {
        let mut preview_env = env.clone();
        preview_env.cache_dir = preview_cache_dir;
        preview_env.color = true;
        let mut sample = Input::parse(SAMPLE_INPUT).unwrap_or_default();
        // The sample's reset times are relative to now, so the limits widget always has a future reset to show.
        let now = env.now.timestamp();
        sample.rate_limits.five_hour.resets_at = Some(now + 2 * 3600 + 13 * 60);
        sample.rate_limits.seven_day.resets_at = Some(now + 3 * 86400 + 5 * 3600);
        Self {
            token,
            port,
            env: env.clone(),
            preview_env,
            sample,
        }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/?t={}", self.port, self.token)
    }

    pub fn preview_cache_dir(&self) -> &Path {
        &self.preview_env.cache_dir
    }

    /// A page on another origin can make the browser resolve its own hostname to 127.0.0.1 (DNS rebinding); the
    /// `Host` header then still names that hostname, which is how such requests are told apart.
    fn is_local_host(&self, host: Option<&str>) -> bool {
        host.is_some_and(|host| {
            host == format!("127.0.0.1:{}", self.port) || host == format!("localhost:{}", self.port)
        })
    }

    /// Compares every byte regardless of where the first difference is, so response timing does not reveal a prefix.
    fn is_token(&self, presented: Option<&str>) -> bool {
        let Some(presented) = presented else {
            return false;
        };
        presented.len() == self.token.len()
            && presented
                .bytes()
                .zip(self.token.bytes())
                .fold(0, |difference, (left, right)| difference | (left ^ right))
                == 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Page,
    State,
    Preview,
    Save,
    Quit,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigBody {
    config: Config,
}

#[derive(Serialize)]
struct State<'a> {
    config: &'a Config,
    defaults: Config,
    /// The settings of the `[general]` table; each widget's are in its catalog entry.
    general: &'static [Opt],
    catalog: Vec<CatalogEntry>,
    config_path: String,
    problems: Vec<String>,
    load_error: Option<String>,
}

#[derive(Serialize)]
struct Preview {
    ansi: String,
    problems: Vec<String>,
}

#[derive(Serialize)]
struct Problems {
    problems: Vec<String>,
}

#[derive(Serialize)]
struct Saved {
    ok: bool,
    path: String,
}

#[derive(Serialize)]
struct Quitting {
    ok: bool,
}

pub(super) fn respond(site: &Site, request: &Request) -> Response {
    if !site.is_local_host(request.header("host")) {
        return Response::error(403, "unexpected Host header");
    }
    let route = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/") => Route::Page,
        ("GET", "/api/state") => Route::State,
        ("POST", "/api/preview") => Route::Preview,
        ("POST", "/api/save") => Route::Save,
        ("POST", "/api/quit") => Route::Quit,
        _ => return Response::error(404, "not found"),
    };
    // Other sites can make the browser send plain requests here but cannot read the page URL or set this header.
    let presented = if route == Route::Page {
        request.query_value("t")
    } else {
        request.header(TOKEN_HEADER)
    };
    if !site.is_token(presented) {
        return Response::error(
            403,
            "missing or wrong token; open the URL printed by `statusrail configure`",
        );
    }
    match route {
        Route::Page => Response {
            status: 200,
            content_type: HTML,
            body: PAGE.to_owned(),
            quit: false,
        },
        Route::State => state(site),
        Route::Preview => with_config(request, |config| preview(site, config)),
        Route::Save => with_config(request, |config| save(&site.env.config_path, config)),
        Route::Quit => Response {
            quit: true,
            ..Response::json(200, &Quitting { ok: true })
        },
    }
}

fn with_config(request: &Request, handle: impl FnOnce(&Config) -> Response) -> Response {
    match serde_json::from_slice::<ConfigBody>(&request.body) {
        Ok(body) => handle(&body.config),
        Err(error) => Response::error(400, &format!("invalid config: {error}")),
    }
}

fn state(site: &Site) -> Response {
    let loaded = Config::load(&site.env.config_path);
    Response::json(
        200,
        &State {
            config: &loaded.config,
            defaults: Config::default(),
            general: GeneralConfig::OPTIONS,
            catalog: widgets::catalog(),
            config_path: site.env.config_path.display().to_string(),
            problems: loaded.config.problems(),
            load_error: loaded.error,
        },
    )
}

fn preview(site: &Site, config: &Config) -> Response {
    Response::json(
        200,
        &Preview {
            ansi: render::render(&site.sample, config, &site.preview_env, Mode::Preview),
            problems: config.problems(),
        },
    )
}

fn save(path: &Path, config: &Config) -> Response {
    let problems = config.problems();
    if !problems.is_empty() {
        return Response::json(422, &Problems { problems });
    }
    let text = match config.to_toml() {
        Ok(text) => text,
        Err(error) => return Response::error(500, &error.to_string()),
    };
    match write_atomically(path, &text) {
        Ok(()) => Response::json(
            200,
            &Saved {
                ok: true,
                path: path.display().to_string(),
            },
        ),
        Err(error) => Response::error(500, &format!("cannot write {}: {error}", path.display())),
    }
}

/// Writes a sibling temp file and renames it over the target, so a reader (the status line renders every few
/// seconds) never sees a half-written config.
fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    // A config that is a symlink into a dotfiles repo stays a symlink: the link's target is replaced, not the link.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    state::replace_durable(&target, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::Sandbox;

    const PORT: u16 = 4173;
    const TOKEN: &str = "0123456789abcdef";

    fn site(sandbox: &Sandbox) -> Site {
        Site::new(
            &sandbox.env,
            PORT,
            TOKEN.to_owned(),
            sandbox.dir.join("preview-cache"),
        )
    }

    fn request(method: &str, target: &str, headers: &[(&str, &str)], body: &Value) -> Request {
        let mut request = Request::parse_head(&format!("{method} {target} HTTP/1.1\r\n")).unwrap();
        request.headers = headers
            .iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), (*value).to_owned()))
            .collect();
        if !body.is_null() {
            request.body = body.to_string().into_bytes();
        }
        request
    }

    /// A request the page itself would send.
    fn api(method: &str, path: &str, body: &Value) -> Request {
        request(
            method,
            path,
            &[("Host", "127.0.0.1:4173"), ("X-Statusrail-Token", TOKEN)],
            body,
        )
    }

    fn body(response: &Response) -> Value {
        serde_json::from_str(&response.body).unwrap()
    }

    #[test]
    fn head_is_parsed_into_method_path_query_and_headers() {
        let request = Request::parse_head(
            "POST /api/save?x=1&t=abc HTTP/1.1\r\nHOST: localhost:1\r\nContent-Length: 12\r\n\r\n",
        )
        .unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/api/save");
        assert_eq!(request.query_value("t"), Some("abc"));
        assert_eq!(request.header("host"), Some("localhost:1"));
        assert_eq!(request.content_length(), Some(12));
        assert!(Request::parse_head("GET /\r\n").is_none());
        let unsized_body =
            Request::parse_head("POST / HTTP/1.1\r\nContent-Length: lots\r\n").unwrap();
        assert_eq!(unsized_body.content_length(), None);
    }

    #[test]
    fn page_needs_the_token_in_the_query() {
        let sandbox = Sandbox::new("configure-page", &[]);
        let site = site(&sandbox);
        let host = [("Host", "localhost:4173")];
        let page = respond(
            &site,
            &request("GET", "/?t=0123456789abcdef", &host, &Value::Null),
        );
        assert_eq!(page.status, 200);
        assert!(page.body.starts_with("<!doctype html>"));
        for target in ["/", "/?t=", "/?t=0123456789abcdeX", "/?t=0123456789abcdef0"] {
            let response = respond(&site, &request("GET", target, &host, &Value::Null));
            assert_eq!(response.status, 403, "{target}");
        }
    }

    #[test]
    fn foreign_host_missing_token_and_unknown_routes_are_refused() {
        let sandbox = Sandbox::new("configure-refuse", &[]);
        let site = site(&sandbox);
        let token = ("X-Statusrail-Token", TOKEN);
        for host in [
            "evil.example",
            "127.0.0.1",
            "127.0.0.1:4174",
            "evil.example:4173",
        ] {
            let rebound = request("GET", "/api/state", &[("Host", host), token], &Value::Null);
            assert_eq!(respond(&site, &rebound).status, 403, "{host}");
        }
        let no_host = request("GET", "/api/state", &[token], &Value::Null);
        assert_eq!(respond(&site, &no_host).status, 403);
        let host = ("Host", "127.0.0.1:4173");
        let no_token = request("POST", "/api/save", &[host], &json!({"config": {}}));
        assert_eq!(respond(&site, &no_token).status, 403);
        assert!(!sandbox.env.config_path.exists());
        // The token in the query does not open the API: only the header does.
        let query_token = request(
            "GET",
            "/api/state?t=0123456789abcdef",
            &[host],
            &Value::Null,
        );
        assert_eq!(respond(&site, &query_token).status, 403);
        for (method, path) in [
            ("GET", "/api/save"),
            ("POST", "/"),
            ("GET", "/favicon.ico"),
            ("DELETE", "/api/state"),
        ] {
            assert_eq!(
                respond(&site, &api(method, path, &Value::Null)).status,
                404,
                "{method} {path}"
            );
        }
    }

    #[test]
    fn state_reports_the_file_or_why_it_could_not_be_read() {
        let sandbox = Sandbox::new("configure-state", &[]);
        let site = site(&sandbox);
        let missing = body(&respond(&site, &api("GET", "/api/state", &Value::Null)));
        assert_eq!(missing["config"], missing["defaults"]);
        assert_eq!(missing["load_error"], Value::Null);
        assert_eq!(
            missing["config_path"],
            sandbox.env.config_path.display().to_string()
        );
        assert!(
            missing["catalog"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["kind"] == "slot")
        );

        fs::create_dir_all(sandbox.env.config_path.parent().unwrap()).unwrap();
        fs::write(&sandbox.env.config_path, "lines = [[\"model\", \"nope\"]]").unwrap();
        let unknown = body(&respond(&site, &api("GET", "/api/state", &Value::Null)));
        assert_eq!(unknown["config"]["lines"], json!([["model", "nope"]]));
        assert!(unknown["problems"][0].as_str().unwrap().contains("nope"));

        fs::write(&sandbox.env.config_path, "lines = 3").unwrap();
        let broken = body(&respond(&site, &api("GET", "/api/state", &Value::Null)));
        assert_eq!(broken["config"], broken["defaults"]);
        assert!(
            broken["load_error"]
                .as_str()
                .unwrap()
                .contains("invalid config")
        );
    }

    #[test]
    fn preview_renders_the_posted_config_in_color_without_touching_real_state() {
        let sandbox = Sandbox::new("configure-preview", &[("NO_COLOR", "1")]);
        let site = site(&sandbox);
        let config = json!({"general": {"separator": " ~ "}, "lines": [["model", "note"], ["nope"]],
            "custom": [{"id": "note", "command": "touch should-not-run"}]});
        let response = respond(
            &site,
            &api("POST", "/api/preview", &json!({"config": config})),
        );
        assert_eq!(response.status, 200);
        let preview = body(&response);
        let ansi = preview["ansi"].as_str().unwrap();
        assert!(
            ansi.contains('\x1b'),
            "color is forced on for the page: {ansi:?}"
        );
        assert!(ansi.contains(" ~ ") && ansi.contains("note"), "{ansi:?}");
        assert!(preview["problems"][0].as_str().unwrap().contains("nope"));
        assert!(
            !sandbox.env.cache_dir.exists(),
            "previews must not write to the real cache directory"
        );

        for bad in [
            json!({"config": {"refresh": 1}}),
            json!({"config": {"context": {"warn": "150%"}}}),
            json!({}),
        ] {
            let response = respond(&site, &api("POST", "/api/preview", &bad));
            assert_eq!(response.status, 400, "{bad}");
            assert!(
                body(&response)["error"]
                    .as_str()
                    .unwrap()
                    .contains("invalid config")
            );
        }
    }

    #[test]
    fn save_writes_toml_the_status_line_can_read_back() {
        let sandbox = Sandbox::new("configure-save", &[]);
        let site = site(&sandbox);
        let config = json!({"general": {"refresh_interval": 2}, "lines": [["model", "note"], ["context"]],
            "context": {"warn": "60%", "danger": 350_000, "bar_warn_fill": "▇", "bar_partial": "▌"},
            "custom": [{"id": "note", "text": "hi", "ttl": 5, "timeout_ms": 250}]});
        let response = respond(&site, &api("POST", "/api/save", &json!({"config": config})));
        assert_eq!(response.status, 200, "{}", response.body);
        assert_eq!(
            body(&response)["path"],
            sandbox.env.config_path.display().to_string()
        );
        let expected: Config = serde_json::from_value(config).unwrap();
        assert_eq!(Config::read(&sandbox.env.config_path).unwrap(), expected);
        let siblings = fs::read_dir(sandbox.env.config_path.parent().unwrap()).unwrap();
        assert_eq!(siblings.count(), 1, "the temp file is renamed away");
    }

    #[test]
    fn save_refuses_a_config_with_problems_and_leaves_the_file_alone() {
        let sandbox = Sandbox::new("configure-save-problems", &[]);
        let site = site(&sandbox);
        let config = json!({"lines": [["nope"]]});
        let response = respond(&site, &api("POST", "/api/save", &json!({"config": config})));
        assert_eq!(response.status, 422);
        assert_eq!(body(&response)["problems"].as_array().unwrap().len(), 1);
        assert!(!sandbox.env.config_path.exists());
        let unreadable = json!({"general": {"refresh_interval": 0}});
        let response = respond(
            &site,
            &api("POST", "/api/save", &json!({"config": unreadable})),
        );
        assert_eq!(response.status, 400);
        assert!(!sandbox.env.config_path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn save_through_a_symlink_replaces_the_target_and_keeps_the_link() {
        let sandbox = Sandbox::new("configure-save-symlink", &[]);
        let site = site(&sandbox);
        let dotfiles = sandbox.dir.join("dotfiles");
        fs::create_dir_all(&dotfiles).unwrap();
        fs::create_dir_all(sandbox.env.config_path.parent().unwrap()).unwrap();
        fs::write(
            dotfiles.join("statusrail.toml"),
            "[general]\nrefresh_interval = 9",
        )
        .unwrap();
        std::os::unix::fs::symlink(dotfiles.join("statusrail.toml"), &sandbox.env.config_path)
            .unwrap();
        let response = respond(
            &site,
            &api(
                "POST",
                "/api/save",
                &json!({"config": {"general": {"refresh_interval": 3}}}),
            ),
        );
        assert_eq!(response.status, 200, "{}", response.body);
        assert!(
            fs::symlink_metadata(&sandbox.env.config_path)
                .unwrap()
                .is_symlink()
        );
        assert_eq!(
            Config::read(&dotfiles.join("statusrail.toml"))
                .unwrap()
                .general
                .refresh_interval
                .get(),
            3
        );
    }

    #[test]
    fn quit_is_the_only_response_that_stops_the_server() {
        let sandbox = Sandbox::new("configure-quit", &[]);
        let site = site(&sandbox);
        assert!(respond(&site, &api("POST", "/api/quit", &Value::Null)).quit);
        assert!(!respond(&site, &api("GET", "/api/state", &Value::Null)).quit);
        let no_token = request(
            "POST",
            "/api/quit",
            &[("Host", "127.0.0.1:4173")],
            &Value::Null,
        );
        assert!(!respond(&site, &no_token).quit);
    }

    #[test]
    fn sample_session_parses_and_the_page_loads_nothing_from_the_network() {
        let sample = Input::parse(SAMPLE_INPUT).unwrap();
        assert!(sample.model.display_name.is_some());
        assert!(sample.context_window.used_percentage.is_some());
        assert!(sample.rate_limits.five_hour.used_percentage.is_some());
        assert!(sample.cost.total_cost_usd.is_some());
        for needle in [
            "http://",
            "https://",
            "//cdn",
            "@import",
            "<link rel=\"stylesheet\"",
        ] {
            assert!(
                !PAGE.contains(needle),
                "the page must work offline but contains {needle:?}"
            );
        }
    }

    /// The text between `open` and the next `\n};`: the body of one of the page's tables.
    fn table(open: &str) -> &'static str {
        let (_, rest) = PAGE.split_once(open).unwrap();
        rest.split_once("\n};").unwrap().0
    }

    /// What follows each `marker` in the page, up to `end`.
    fn named_after(marker: &'static str, end: char) -> impl Iterator<Item = &'static str> {
        PAGE.split(marker)
            .skip(1)
            .filter_map(move |rest| rest.split(end).next())
    }

    #[test]
    fn the_page_has_a_field_for_every_kind_of_setting() {
        let to_field = table("const toField = {");
        let (_, rest) = PAGE.split_once("const fromField = {").unwrap();
        let (from_field, _) = rest.split_once("\n  };").unwrap();
        let declared = GeneralConfig::OPTIONS.iter().chain(
            crate::widgets::catalog()
                .into_iter()
                .flat_map(|entry| entry.options),
        );
        for option in declared {
            let sent = serde_json::to_value(option).unwrap();
            let kind = sent["kind"].as_str().unwrap();
            assert!(
                to_field.contains(&format!("\n  {kind}: (")),
                "the page cannot show a {kind:?} setting"
            );
            assert!(
                from_field.contains(&format!("\n    {kind}: (")),
                "the page cannot read a {kind:?} setting"
            );
        }
    }

    #[test]
    fn every_text_of_the_page_has_a_chinese_version() {
        let (english, chinese) = (table("const EN = {"), table("const ZH = {"));
        let has = |table: &str, key: &str| table.contains(&format!("\n  {key}: "));
        let markup: Vec<&str> = ["data-t=\"", "data-t-aria-label=\"", "data-t-placeholder=\""]
            .into_iter()
            .flat_map(|marker| named_after(marker, '"'))
            .collect();
        assert!(markup.len() > 10, "the markup keys were not found");
        for key in &markup {
            assert!(has(chinese, key), "no Chinese for the markup text {key:?}");
        }
        let script: Vec<&str> = named_after("msg('", '\'').collect();
        assert!(script.len() > 60, "the script keys were not found");
        for key in script {
            assert!(has(chinese, key), "no Chinese for the message {key:?}");
            assert!(
                has(english, key) || markup.contains(&key),
                "no English for the message {key:?}"
            );
        }
        let widgets = table("const ZH_WIDGETS = {");
        let options = table("const ZH_OPTIONS = {");
        let mut declared: Vec<String> = GeneralConfig::OPTIONS
            .iter()
            .map(|option| format!("general.{}", option.key))
            .collect();
        for entry in crate::widgets::catalog() {
            assert!(
                widgets.contains(&format!("\n  {}: [", entry.id)),
                "no Chinese name for the widget {:?}",
                entry.id
            );
            declared.extend(
                entry
                    .options
                    .iter()
                    .map(|option| format!("{}.{}", entry.id, option.key)),
            );
        }
        assert!(declared.len() > 10, "the declared settings were not found");
        for setting in &declared {
            assert!(
                options.contains(&format!("\n  '{setting}': [")),
                "no Chinese for the setting {setting:?}"
            );
        }
        assert_eq!(
            options.matches("\n  '").count(),
            declared.len(),
            "ZH_OPTIONS has an entry for a setting that is not declared"
        );
    }

    #[test]
    fn responses_carry_length_and_lockdown_headers() {
        let text = String::from_utf8(Response::error(404, "not found").to_bytes()).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 404 Not Found\r\n"));
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
        assert!(head.contains("Connection: close"));
        assert!(head.contains("frame-ancestors 'none'"));
        assert_eq!(body, r#"{"error":"not found"}"#);
    }
}
