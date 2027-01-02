//! Reads Chilpa's plugin centre and notification JSON documents into
//! bounded, sanitised data structures.
//!
//! Every text read from JSON passes through [`clean`], stripping control and
//! format characters (bidi overrides, zero-width marks) and capping length.
//! Secret values are never stored in [`FormDoc::values`].

use serde_json::Value;
use std::collections::BTreeMap;

pub const MAX_PLUGINS: usize = 500;
pub const MAX_CATALOG: usize = 1000;
pub const MAX_PERMISSIONS: usize = 64;
pub const MAX_TEXT: usize = 400;
pub const MAX_URL: usize = 2048;
pub const MAX_REPOSITORIES: usize = 128;
pub const MAX_FORM_ITEMS: usize = 128;
/// Chilpa's form check: text and secret values are at most 64 KiB.
pub const MAX_VALUE_BYTES: usize = 64 * 1024;
/// Chilpa's path control accepts a `file://` URL of at most 8192 bytes.
pub const MAX_PATH_VALUE: usize = 8192;
/// Secret buffers stay on the existing 4096-byte cap.
pub const MAX_SECRET_BYTES: usize = 4096;

/// Why a document could not be read.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The plugin centre's document is not JSON.
    NotJson,
}

/// A text from the document: no control or format characters (bidirectional overrides, zero-width marks), at most `max` characters.
pub fn clean(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !format(*c))
        .take(max)
        .collect()
}

/// Like [`clean`], then cut so the UTF-8 length is at most `max_bytes`.
pub fn clean_bytes(text: &str, max_bytes: usize) -> String {
    let cleaned = clean(text, max_bytes);
    if cleaned.len() <= max_bytes {
        return cleaned;
    }
    let mut end = max_bytes;
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    cleaned[..end].to_string()
}

fn cap_length(raw: Option<u64>, default: usize, cap: usize) -> usize {
    let n = raw.map(|n| n as usize).unwrap_or(default);
    n.clamp(1, cap)
}

/// Characters that draw nothing or change how text reads: soft hyphen, Arabic number signs, bidirectional controls and line separators, zero-width and joiner marks, invisible operators, Hangul and half-width fillers, byte order mark, interlinear marks, tag characters. A fixed list of the format (Cf) characters, plus the fillers that look empty.
fn format(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{600}'..='\u{605}'
            | '\u{61c}'
            | '\u{6dd}'
            | '\u{70f}'
            | '\u{890}'..='\u{891}'
            | '\u{8e2}'
            | '\u{115f}'..='\u{1160}'
            | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}'
            | '\u{110cd}'
            | '\u{13430}'..='\u{1343f}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e007f}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{e0100}'..='\u{e01ef}'
    )
}

pub(crate) fn text(v: &Value, max: usize) -> String {
    clean(v.as_str().unwrap_or(""), max)
}

/// Checks whether a URL is a clean HTTP(S) address without embedded credentials.
pub fn valid_web_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_URL
        || trimmed.chars().any(|c| c.is_control() || format(c))
    {
        return false;
    }
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty() && !authority.contains('@')
}

/// Integration preferences of an installed plugin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Integration {
    pub integrate_albums: bool,
    pub integrate_tracks: bool,
    pub integrate_home: bool,
    pub genres_from_musicbrainz: bool,
    pub composers_from_musicbrainz: bool,
}

/// One installed plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub enabled: bool,
    /// What the plugin centre says is wrong, or empty.
    pub problem: String,
    /// What it asks to be allowed to do, in words.
    pub permissions: Vec<String>,
    pub native: bool,
    pub settings: bool,
    pub downloads: bool,
    pub download_access: String,
    pub folder_write: bool,
    pub export_folder: String,
    pub limited_network: bool,
    pub unavailable: String,
    pub third_party: bool,
    pub third_party_by: String,
    pub integration_available: bool,
    pub integration: Integration,
    pub library_kinds: Vec<String>,
    pub library_count: u64,
    pub library_visible: bool,
    pub sidebar_position: Option<usize>,
    pub sidebar_count: usize,
    pub tint: bool,
    pub has_origin: bool,
}

/// One catalog entry (official native, third-party, or compatible).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogOffer {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub category: String,
    pub repository: String,
    pub repository_id: String,
    pub digest_alg: String,
    pub digest_val: String,
    pub adapter: String,
    pub problem: String,
    pub unavailable: String,
    pub update: bool,
    pub third_party: bool,
    pub third_party_by: String,
    pub compatible: bool,
    pub platform_build: bool,
    pub light: String,
}

/// A configured plugin repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    pub id: String,
    pub url: String,
}

/// A permission review prepared by the facade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub id: String,
    pub name: String,
    pub version: String,
    pub permissions: Vec<String>,
    pub revision: String,
    pub complete: bool,
    pub update: bool,
    pub local_update: bool,
    pub path: String,
    pub repository: String,
}

/// A compatible plugin inspection proposal before install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub id: String,
    pub catalog_id: String,
    pub repository_id: String,
    pub name: String,
    pub version: String,
    pub domains: Vec<String>,
    pub permissions: Vec<String>,
    pub limitations: Vec<String>,
    pub complete: bool,
}

/// Validation status for compatible plugin inspection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Validation {
    pub id: String,
    pub repository_id: String,
    pub state: String,
    pub problem: String,
}

/// One choice in a `Select` form control.
#[derive(Clone, Debug, PartialEq)]
pub struct FormChoice {
    pub label: String,
    pub value: Value,
}

/// Supported form controls from `chilpa-plugin`.
#[derive(Clone, Debug, PartialEq)]
pub enum FormControl {
    Text {
        max_length: usize,
    },
    Secret {
        max_length: usize,
    },
    Toggle,
    Path {
        directory: bool,
    },
    Copy,
    Number {
        integer: bool,
        min: Option<f64>,
        max: Option<f64>,
    },
    Select {
        choices: Vec<FormChoice>,
    },
}

/// One field in a plugin settings form.
#[derive(Clone, Debug, PartialEq)]
pub struct FormField {
    pub key: String,
    pub label: String,
    pub description: String,
    pub required: bool,
    pub control: FormControl,
}

/// Effect level for destructive form actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestructiveEffect {
    Account,
    Files,
    Settings,
    Cache,
}

/// One button/action on a plugin settings form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormAction {
    pub key: String,
    pub label: String,
    pub fields: Vec<String>,
    pub destructive: Option<DestructiveEffect>,
}

/// Browser redirect capture details declared by a form link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkCapture {
    pub until: String,
    pub action: String,
    pub field: String,
    pub user_agent: Option<String>,
}

/// One link on a plugin settings form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormLink {
    pub url: String,
    pub label: String,
    pub primary: bool,
    pub capture: Option<LinkCapture>,
}

/// A step in a settings wizard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WizardStep {
    pub label: String,
    pub state: String,
}

/// Wizard header and wait instructions on a settings form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormWizard {
    pub steps: Vec<WizardStep>,
    pub step: u64,
    pub eyebrow: String,
    pub title: String,
    pub description: String,
    pub waiting: bool,
}

/// Status block on a settings form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormStatus {
    pub phase: String,
    pub label: String,
    pub description: String,
}

/// A plugin settings form document returned by `settings.open` / `settings.submit`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormDoc {
    pub revision: Value,
    pub page: String,
    pub status: FormStatus,
    pub wizard: Option<FormWizard>,
    pub progress: Option<(u64, u64)>,
    pub notices: Vec<String>,
    pub content: Vec<String>,
    pub fields: Vec<FormField>,
    pub actions: Vec<FormAction>,
    pub unsupported: Vec<String>,
    pub values: BTreeMap<String, Value>,
    pub links: Vec<FormLink>,
}

/// Polling instructions while waiting for sign-in or background work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitState {
    pub every_ms: u64,
    pub over: bool,
}

/// Sign-in completion counter published by Chilpa.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    pub number: u64,
    pub front: bool,
}

/// An update or new-plugin notice from `plugin_notifications`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateNotice {
    pub id: String,
    pub repository: String,
    pub name: String,
    pub version: String,
    pub adapter: String,
    pub phase: String,
    pub message: String,
    pub read: bool,
    pub requested: bool,
    pub third_party: bool,
}

/// Snapshot of `plugin_notifications`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdatesSnapshot {
    pub automatic: bool,
    pub checked: u64,
    pub error: String,
    pub unread: usize,
    pub items: Vec<UpdateNotice>,
}

/// What the plugin centre said, as far as the page uses it.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// The document has a list of installed plugins, though it may be an empty one. The first documents have none yet.
    pub listed: bool,
    /// The items are the plugins loaded from this computer, put in by the page's owner in place of the centre's list.
    pub early: bool,
    pub items: Vec<Item>,
    pub native_catalog: Vec<CatalogOffer>,
    pub compatible_catalog: Vec<CatalogOffer>,
    /// Chilpa's compatible-catalog tab in this document: `uninspected`, `valid`, or `incompatible`.
    pub catalog_tab: String,
    /// Chilpa's catalog search text in this document, lowercased as Chilpa stores it.
    pub catalog_query: String,
    pub installed_catalog: Vec<CatalogOffer>,
    pub approval: Option<Approval>,
    pub proposal: Option<Proposal>,
    pub validation: Option<Validation>,
    pub error: String,
    pub repositories: Vec<Repository>,
    pub native_repository: String,
    pub third_party_repository: String,
    pub process_available: bool,
    pub process_reason: String,
    pub compatibility_available: bool,
    pub compatibility_reason: String,
    pub web_sign_in: bool,
    pub settings_id: Option<String>,
    pub settings_loading_id: Option<String>,
    pub form: Option<FormDoc>,
    pub pages: Vec<String>,
    pub wait: Option<WaitState>,
    pub settled: Option<Settled>,
    pub busy: bool,
    pub working: bool,
    pub operation: String,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            listed: false,
            early: false,
            items: Vec::new(),
            native_catalog: Vec::new(),
            compatible_catalog: Vec::new(),
            catalog_tab: String::new(),
            catalog_query: String::new(),
            installed_catalog: Vec::new(),
            approval: None,
            proposal: None,
            validation: None,
            error: String::new(),
            repositories: Vec::new(),
            native_repository: String::new(),
            third_party_repository: String::new(),
            process_available: true,
            process_reason: String::new(),
            compatibility_available: false,
            compatibility_reason: String::new(),
            web_sign_in: false,
            settings_id: None,
            settings_loading_id: None,
            form: None,
            pages: Vec::new(),
            wait: None,
            settled: None,
            busy: false,
            working: false,
            operation: String::new(),
        }
    }
}

/// The words of a list, and whether all of it is here: false when the list or one of its texts was cut (a cut text ends in an ellipsis, a cut list in a line that says how many are missing).
pub(crate) fn words(v: &Value) -> (Vec<String>, bool) {
    let all = v.as_array().map(|a| a.as_slice()).unwrap_or_default();
    let mut whole = all.len() <= MAX_PERMISSIONS;
    let mut out: Vec<String> = all
        .iter()
        .take(MAX_PERMISSIONS)
        .map(|w| {
            let full = clean(w.as_str().unwrap_or(""), usize::MAX);
            if full.chars().count() > MAX_TEXT {
                whole = false;
                format!("{}…", full.chars().take(MAX_TEXT - 1).collect::<String>())
            } else {
                full
            }
        })
        .collect();
    if all.len() > MAX_PERMISSIONS {
        out.push(chilpa_chiltuipa_lang::t_args(
            "(+{} more not shown)",
            &[&(all.len() - MAX_PERMISSIONS).to_string()],
        ));
    }
    (out, whole)
}

fn read_offer(row: &Value, compatible: bool) -> Option<CatalogOffer> {
    let id = text(&row["id"], 120);
    if id.is_empty() {
        return None;
    }
    Some(CatalogOffer {
        id,
        name: text(&row["name"], 120),
        version: text(&row["version"], 40),
        author: text(&row["author"], 120),
        description: text(&row["description"], MAX_TEXT),
        category: text(&row["category"], 64),
        repository: text(&row["repository"], MAX_URL),
        repository_id: text(&row["repository_id"], 64),
        digest_alg: text(&row["digest"]["algorithm"], 16),
        digest_val: text(&row["digest"]["value"], 128),
        adapter: text(&row["adapter"], 32),
        problem: text(&row["problem"], MAX_TEXT),
        unavailable: text(&row["unavailable"], MAX_TEXT),
        update: row["update"].as_bool().unwrap_or(false),
        third_party: row["third_party"].as_bool().unwrap_or(false),
        third_party_by: text(&row["third_party_by"], 64),
        compatible,
        platform_build: row["platform_build"].as_bool().unwrap_or(false),
        light: text(&row["light"], 32),
    })
}

fn secret_keys_of(fields: &[Value]) -> Vec<String> {
    fields
        .iter()
        .filter(|f| f["control"]["type"].as_str() == Some("secret"))
        .map(|f| text(&f["key"], 256))
        .collect()
}

fn read_form_fields(raw: &[Value]) -> Vec<FormField> {
    raw.iter()
        .take(MAX_FORM_ITEMS)
        .filter_map(|f| {
            let key = text(&f["key"], 256);
            if key.is_empty() {
                return None;
            }
            let ctrl = &f["control"];
            let control = match ctrl["type"].as_str()? {
                "text" => FormControl::Text {
                    max_length: cap_length(ctrl["max_length"].as_u64(), 512, MAX_VALUE_BYTES),
                },
                "secret" => FormControl::Secret {
                    max_length: cap_length(ctrl["max_length"].as_u64(), 512, MAX_SECRET_BYTES),
                },
                "toggle" => FormControl::Toggle,
                "path" => FormControl::Path {
                    directory: ctrl["directory"].as_bool().unwrap_or(false),
                },
                "copy" => FormControl::Copy,
                "number" => FormControl::Number {
                    integer: ctrl["integer"].as_bool().unwrap_or(false),
                    min: ctrl["min"].as_f64(),
                    max: ctrl["max"].as_f64(),
                },
                "select" => {
                    let choices = ctrl["choices"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(MAX_FORM_ITEMS)
                        .map(|c| FormChoice {
                            label: text(&c["label"], 120),
                            value: c["value"].clone(),
                        })
                        .collect();
                    FormControl::Select { choices }
                }
                _ => return None,
            };
            Some(FormField {
                key,
                label: text(&f["label"], 200),
                description: text(&f["description"], MAX_TEXT),
                required: f["required"].as_bool().unwrap_or(false),
                control,
            })
        })
        .collect()
}

fn value_limit(field: &FormField) -> usize {
    match field.control {
        FormControl::Path { .. } => MAX_PATH_VALUE,
        FormControl::Text { max_length } | FormControl::Secret { max_length } => max_length,
        _ => MAX_VALUE_BYTES,
    }
}

fn read_form_values(
    raw: &Value,
    fields: &[FormField],
    secret_keys: &[String],
) -> BTreeMap<String, Value> {
    let mut values = BTreeMap::new();
    let Some(map) = raw.as_object() else {
        return values;
    };
    for (k, val) in map {
        let k = clean(k, 256);
        if secret_keys.iter().any(|s| s == &k) {
            continue;
        }
        let Some(field) = fields.iter().find(|f| f.key == k) else {
            continue;
        };
        if matches!(field.control, FormControl::Secret { .. }) {
            continue;
        }
        let cleaned = match val {
            Value::String(s) => Value::String(clean_bytes(s, value_limit(field))),
            other => other.clone(),
        };
        values.insert(k, cleaned);
    }
    values
}

fn read_form(v: &Value) -> Option<FormDoc> {
    if !v.is_object() {
        return None;
    }
    let raw_fields: Vec<Value> = v["form"]["fields"].as_array().cloned().unwrap_or_default();
    let secret_keys = secret_keys_of(&raw_fields);
    let fields = read_form_fields(&raw_fields);
    let actions = v["form"]["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_FORM_ITEMS)
        .filter_map(|a| {
            let key = text(
                if a["key"].is_string() {
                    &a["key"]
                } else {
                    &a["id"]
                },
                256,
            );
            if key.is_empty() {
                return None;
            }
            let destructive = match a["destructive"].as_str() {
                Some("account") => Some(DestructiveEffect::Account),
                Some("files") => Some(DestructiveEffect::Files),
                Some("settings") => Some(DestructiveEffect::Settings),
                Some("cache") => Some(DestructiveEffect::Cache),
                _ => None,
            };
            let fields = a["fields"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|k| k.as_str())
                .map(|k| clean(k, 256))
                .collect();
            Some(FormAction {
                key,
                label: text(&a["label"], 120),
                fields,
                destructive,
            })
        })
        .collect();
    let unsupported = v["form"]["unsupported"]
        .as_array()
        .into_iter()
        .flatten()
        .take(32)
        .map(|u| text(u, 200))
        .collect();
    let values = read_form_values(&v["values"], &fields, &secret_keys);
    let links = v["links"]
        .as_array()
        .into_iter()
        .flatten()
        .take(32)
        .filter_map(|l| {
            let url = text(&l["url"], MAX_URL);
            if url.is_empty() {
                return None;
            }
            let cap = &l["capture"];
            let capture = if cap.is_object() {
                let until = text(&cap["until"], MAX_URL);
                let action = text(&cap["action"], 64);
                let field = text(&cap["field"], 64);
                if !until.is_empty() && !action.is_empty() && !field.is_empty() {
                    Some(LinkCapture {
                        until,
                        action,
                        field,
                        user_agent: cap["user_agent"]
                            .as_str()
                            .map(|s| clean(s, 512))
                            .filter(|s| !s.is_empty()),
                    })
                } else {
                    None
                }
            } else {
                None
            };
            Some(FormLink {
                url,
                label: text(&l["label"], 200),
                primary: l["primary"].as_bool().unwrap_or(false),
                capture,
            })
        })
        .collect();
    let w = &v["wizard"];
    let wizard = if w.is_object() {
        Some(FormWizard {
            steps: w["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .take(8)
                .map(|s| WizardStep {
                    label: text(&s["label"], 80),
                    state: text(&s["state"], 32),
                })
                .collect(),
            step: w["step"].as_u64().unwrap_or(0),
            eyebrow: text(&w["eyebrow"], 120),
            title: text(&w["title"], 200),
            description: text(&w["description"], MAX_TEXT),
            waiting: w["waiting"].as_bool().unwrap_or(false),
        })
    } else {
        None
    };
    let progress = v["progress"].as_object().and_then(|p| {
        let total = p.get("total")?.as_u64()?;
        let done = p.get("done").and_then(Value::as_u64).unwrap_or(0);
        (total > 0).then_some((done, total))
    });
    let notices = v["notices"]
        .as_array()
        .into_iter()
        .flatten()
        .take(32)
        .map(|n| text(n, MAX_TEXT))
        .filter(|s| !s.is_empty())
        .collect();
    let content = v["content"]
        .as_array()
        .into_iter()
        .flatten()
        .take(32)
        .map(|c| text(&c["text"], MAX_TEXT))
        .filter(|s| !s.is_empty())
        .collect();
    Some(FormDoc {
        revision: v["revision"].clone(),
        page: text(&v["page"], 200),
        status: FormStatus {
            phase: text(&v["status"]["phase"], 32),
            label: text(&v["status"]["label"], 120),
            description: text(&v["status"]["description"], MAX_TEXT),
        },
        wizard,
        progress,
        notices,
        content,
        fields,
        actions,
        unsupported,
        values,
        links,
    })
}

/// Reads the plugin centre's document (`plugin_center_json`).
pub fn read(json: &str) -> Result<Snapshot, Error> {
    let doc: Value = serde_json::from_str(json).map_err(|_| Error::NotJson)?;
    let items = doc["installed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["id"].as_str().is_some_and(|id| !id.is_empty()))
        .take(MAX_PLUGINS)
        .map(|row| {
            let integ = &row["integration"];
            Item {
                id: text(&row["id"], 120),
                name: text(&row["name"], 120),
                version: text(&row["version"], 40),
                author: text(&row["author"], 120),
                description: text(&row["description"], MAX_TEXT),
                enabled: row["enabled"].as_bool().unwrap_or(false),
                problem: text(&row["problem"], MAX_TEXT),
                permissions: words(&row["permissions"]).0,
                native: row["native"].as_bool().unwrap_or(false),
                settings: row["settings"].as_bool().unwrap_or(false),
                downloads: row["downloads"].as_bool().unwrap_or(false),
                download_access: text(&row["download_access"], 32),
                folder_write: row["folder_write"].as_bool().unwrap_or(false),
                export_folder: text(&row["export_folder"], MAX_URL),
                limited_network: row["limited_network"].as_bool().unwrap_or(false),
                unavailable: text(&row["unavailable"], MAX_TEXT),
                third_party: row["third_party"].as_bool().unwrap_or(false),
                third_party_by: text(&row["third_party_by"], 64),
                integration_available: row["integration_available"].as_bool().unwrap_or(false),
                integration: Integration {
                    integrate_albums: integ["integrate_albums"].as_bool().unwrap_or(false),
                    integrate_tracks: integ["integrate_tracks"].as_bool().unwrap_or(false),
                    integrate_home: integ["integrate_home"].as_bool().unwrap_or(false),
                    genres_from_musicbrainz: integ["genres_from_musicbrainz"]
                        .as_bool()
                        .unwrap_or(false),
                    composers_from_musicbrainz: integ["composers_from_musicbrainz"]
                        .as_bool()
                        .unwrap_or(false),
                },
                library_kinds: row["library_kinds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|k| k.as_str())
                    .map(|k| clean(k, 32))
                    .collect(),
                library_count: row["library_count"].as_u64().unwrap_or(0),
                library_visible: row["library_visible"].as_bool().unwrap_or(false),
                sidebar_position: row["sidebar_position"].as_u64().map(|n| n as usize),
                sidebar_count: row["sidebar_count"].as_u64().unwrap_or(0) as usize,
                tint: row["tint"].as_bool().unwrap_or(false),
                has_origin: !row["origin"].is_null(),
            }
        })
        .collect();
    let native_catalog = doc["native_catalog"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_CATALOG)
        .filter_map(|r| read_offer(r, false))
        .collect();
    let compatible_catalog = doc["catalog"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_CATALOG)
        .filter_map(|r| read_offer(r, true))
        .collect();
    let catalog_tab = text(&doc["tab"], 32);
    let catalog_query = text(&doc["query"], 120);
    let installed_catalog = doc["installed_catalog"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_CATALOG)
        .filter_map(|r| read_offer(r, true))
        .collect();
    let a = &doc["approval"];
    let approval = a["id"].as_str().map(|id| {
        let (permissions, complete) = words(&a["permissions"]);
        Approval {
            id: clean(id, 120),
            name: text(&a["name"], 120),
            version: text(&a["version"], 40),
            permissions,
            revision: text(&a["revision"], 128),
            complete,
            update: a["update"].as_bool().unwrap_or(false),
            local_update: a["local_update"].as_bool().unwrap_or(false),
            path: text(&a["path"], MAX_URL),
            repository: text(&a["repository"], 64),
        }
    });
    let p = &doc["proposal"];
    let proposal = p["id"].as_str().map(|id| {
        let (permissions, complete) = words(&p["permissions"]);
        let domains = p["domains"]
            .as_array()
            .into_iter()
            .flatten()
            .take(64)
            .map(|d| text(d, 200))
            .collect();
        let limitations = p["inspection"]["limitations"]
            .as_array()
            .into_iter()
            .flatten()
            .take(32)
            .map(|l| text(l, MAX_TEXT))
            .collect();
        Proposal {
            id: clean(id, 120),
            catalog_id: text(&p["catalog_id"], 120),
            repository_id: text(&p["repository_id"], 64),
            name: text(&p["name"], 120),
            version: text(&p["version"], 40),
            domains,
            permissions,
            limitations,
            complete,
        }
    });
    let v = &doc["validation"];
    let validation = v["id"].as_str().map(|id| Validation {
        id: clean(id, 120),
        repository_id: text(&v["repository_id"], 64),
        state: text(&v["state"], 32),
        problem: text(&v["problem"], MAX_TEXT),
    });
    let repositories = doc["repositories"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_REPOSITORIES)
        .filter_map(|r| {
            let id = text(&r["id"], 64);
            let url = text(&r["url"], MAX_URL);
            (!id.is_empty() && !url.is_empty()).then_some(Repository { id, url })
        })
        .collect();
    let proc = &doc["process_plugins"];
    let process_available = proc["available"].as_bool().unwrap_or(true);
    let process_reason = text(&proc["reason"], MAX_TEXT);
    let compat = &doc["compatibility"];
    let compatibility_available = compat["available"].as_bool().unwrap_or(false);
    let compatibility_reason = text(&compat["reason"], MAX_TEXT);
    let wait = doc["wait"].as_object().and_then(|w| {
        let every_ms = w.get("every")?.as_u64()?;
        let over = w.get("over").and_then(Value::as_bool).unwrap_or(false);
        Some(WaitState { every_ms, over })
    });
    let settled = doc["settled"].as_object().and_then(|s| {
        Some(Settled {
            number: s.get("number")?.as_u64()?,
            front: s.get("front").and_then(Value::as_bool).unwrap_or(false),
        })
    });
    Ok(Snapshot {
        listed: doc["installed"].is_array(),
        early: false,
        items,
        native_catalog,
        compatible_catalog,
        catalog_tab,
        catalog_query,
        installed_catalog,
        approval,
        proposal,
        validation,
        error: text(&doc["error"], MAX_TEXT),
        repositories,
        native_repository: text(&doc["native_repository"], MAX_URL),
        third_party_repository: text(&doc["third_party_repository"], MAX_URL),
        process_available,
        process_reason,
        compatibility_available,
        compatibility_reason,
        web_sign_in: doc["web_sign_in"].as_bool().unwrap_or(false),
        settings_id: doc["settings_id"].as_str().map(|s| clean(s, 120)),
        settings_loading_id: doc["settings_loading_id"].as_str().map(|s| clean(s, 120)),
        form: read_form(&doc["form"]),
        pages: doc["pages"]
            .as_array()
            .into_iter()
            .flatten()
            .take(32)
            .map(|p| text(p, 200))
            .collect(),
        wait,
        settled,
        busy: doc["busy"].as_bool().unwrap_or(false),
        working: doc["working"].as_bool().unwrap_or(false),
        operation: text(&doc["operation"], 64),
    })
}

/// Reads the plugin updates document (`plugin_notifications`).
pub fn read_updates(json: &str) -> Result<UpdatesSnapshot, Error> {
    let doc: Value = serde_json::from_str(json).map_err(|_| Error::NotJson)?;
    let items = doc["items"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_PLUGINS)
        .filter_map(|row| {
            let id = text(&row["id"], 120);
            if id.is_empty() {
                return None;
            }
            Some(UpdateNotice {
                id,
                repository: text(&row["repository"], 64),
                name: text(&row["name"], 120),
                version: text(&row["version"], 40),
                adapter: text(&row["adapter"], 32),
                phase: text(&row["phase"], 32),
                message: text(&row["message"], MAX_TEXT),
                read: row["read"].as_bool().unwrap_or(false),
                requested: row["requested"].as_bool().unwrap_or(false),
                third_party: row["third_party"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    Ok(UpdatesSnapshot {
        automatic: doc["automatic"].as_bool().unwrap_or(false),
        checked: doc["checked"].as_u64().unwrap_or(0),
        error: text(&doc["error"], MAX_TEXT),
        unread: doc["unread"].as_u64().unwrap_or(0) as usize,
        items,
    })
}

/// Whether the plugin centre's document about updates says that they are made automatically; anything unreadable is a no.
pub fn automatic(json: &str) -> bool {
    serde_json::from_str::<Value>(json).is_ok_and(|doc| doc["automatic"] == true)
}

/// The `file://` address of a typed local path, as Chilpa takes it; `None` for one that names no file here (`~/` without a home, an address of another machine).
pub fn file_url_of(raw: &str) -> Option<String> {
    let typed = raw.trim();
    let url = if let Some(rest) = typed.strip_prefix("file://") {
        let local = rest.starts_with('/') || rest.starts_with("localhost/") || (cfg!(windows) && !rest.is_empty());
        local.then(|| typed.to_string())?
    } else {
        let home = std::env::var_os("HOME").or_else(|| std::env::home_dir().filter(|_| cfg!(windows)).map(Into::into));
        let path = std::path::absolute(typed_path(typed, home)?).ok()?;
        url_of_path(path.as_os_str().as_encoded_bytes(), cfg!(windows))
    };
    (url.len() <= MAX_PATH_VALUE).then_some(url)
}

/// What was typed as a path, with `~/` as the home folder.
pub(crate) fn typed_path(typed: &str, home: Option<std::ffi::OsString>) -> Option<std::path::PathBuf> {
    match typed.strip_prefix("~/").or_else(|| typed.strip_prefix("~\\").filter(|_| cfg!(windows))) {
        Some(rest) => home.filter(|home| !home.is_empty()).map(|home| std::path::PathBuf::from(home).join(rest)),
        None => (!typed.is_empty()).then(|| typed.into()),
    }
}

/// An absolute path as an address. On Windows `C:\a` is `file:///C:/a` and `\\server\share` is `file://server/share`.
pub(crate) fn url_of_path(path: &[u8], windows: bool) -> String {
    let path: Vec<u8> = path.iter().map(|b| if windows && *b == b'\\' { b'/' } else { *b }).collect();
    let (mut url, path) = if !windows {
        (String::from("file://"), &path[..])
    } else if let Some(share) = path.strip_prefix(b"//?/UNC/") {
        (String::from("file://"), share)
    } else {
        let path = path.strip_prefix(b"//?/").unwrap_or(&path);
        path.strip_prefix(b"//").map_or((String::from("file:///"), path), |share| (String::from("file://"), share))
    };
    for (at, b) in path.iter().enumerate() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => url.push(*b as char),
            b':' if windows && at == 1 => url.push(':'),
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

/// Adds the package name when Chilpa names `bwrap` or a missing web engine.
pub fn with_package_name(reason: &str) -> String {
    let translated = chilpa_chiltuipa_lang::translate(reason);
    if reason.contains("bwrap") && !reason.contains("bubblewrap") {
        format!("{translated} ({})", chilpa_chiltuipa_lang::t("package: bubblewrap"))
    } else {
        translated
    }
}
