//! Drive requests run in Mecode. Agents receive file content, never Google credentials.
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeSet, HashSet, VecDeque}, time::Duration};
use url::Url;

pub const SCOPES: &str = "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/drive.file";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const FOLDER: &str = "application/vnd.google-apps.folder";
const DOC: &str = "application/vnd.google-apps.document";
const SHORTCUT: &str = "application/vnd.google-apps.shortcut";
const META: &str = "id,name,mimeType,parents,trashed,capabilities(canAddChildren,canDownload)";
const MAX_FILE: usize = 2 * 1024 * 1024;
const MAX_TEXT: usize = 256 * 1024;
pub type Result<T> = std::result::Result<T, &'static str>;

#[derive(Serialize, Deserialize)]
pub(crate) struct Credentials {
    pub client: String,
    pub secret: String,
    pub refresh: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Folder {
    pub id: String,
    pub name: String,
    resource_key: Option<String>,
    #[serde(default)]
    pub agents: BTreeSet<String>,
}

#[derive(Serialize)]
pub struct DriveStatus {
    pub connected: bool,
    pub folder: Option<String>,
    pub agents: BTreeSet<String>,
}

pub enum Output {
    Json(Value),
    File { details: Value, uri: String, mime: String, blob: String },
}

pub(crate) struct Drive {
    http: Client,
    files: Url,
    upload: Url,
    token: Url,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    id: String,
    name: String,
    mime_type: String,
    #[serde(default)]
    parents: Vec<String>,
    #[serde(default)]
    trashed: bool,
    #[serde(default)]
    capabilities: Capabilities,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Capabilities {
    #[serde(default)]
    can_add_children: bool,
    #[serde(default)]
    can_download: bool,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn folder_address(value: &str) -> Result<(String, Option<String>)> {
    let value = value.trim();
    if valid_id(value) && value != "root" {
        return Ok((value.to_owned(), None));
    }
    let url = Url::parse(value).map_err(|_| "folder")?;
    if url.scheme() != "https" || url.host_str() != Some("drive.google.com") || url.port().is_some()
        || !url.username().is_empty() || url.password().is_some() {
        return Err("folder");
    }
    let parts: Vec<_> = url.path_segments().ok_or("folder")?.collect();
    let id = parts.windows(2).find(|pair| pair[0] == "folders").map(|pair| pair[1].to_owned())
        .or_else(|| (url.path() == "/open").then(|| url.query_pairs().find(|(key, _)| key == "id")).flatten().map(|(_, id)| id.into_owned()))
        .filter(|id| valid_id(id) && id != "root").ok_or("folder")?;
    let resource_key = url.query_pairs().find(|(key, _)| key == "resourcekey")
        .map(|(_, key)| valid_id(&key).then(|| key.into_owned()).ok_or("folder")).transpose()?;
    Ok((id, resource_key))
}

async fn checked(response: Response) -> Result<Response> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED => Err("auth"),
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => Err("access"),
        _ => Err("network"),
    }
}

async fn bounded(mut response: Response, max: usize) -> Result<Vec<u8>> {
    if response.content_length().is_some_and(|len| len > max as u64) {
        return Err("size");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "network")? {
        if bytes.len() + chunk.len() > max {
            return Err("size");
        }
        bytes.extend(chunk);
    }
    Ok(bytes)
}

impl Drive {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            http: Client::builder().redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(15)).build().map_err(|_| "network")?,
            files: Url::parse("https://www.googleapis.com/drive/v3/files").unwrap(),
            upload: Url::parse("https://www.googleapis.com/upload/drive/v3/files").unwrap(),
            token: Url::parse(TOKEN_URL).unwrap(),
        })
    }

    pub(crate) async fn access_token(&self, cred: &Credentials) -> Result<String> {
        let body: String = url::form_urlencoded::Serializer::new(String::new()).extend_pairs([
            ("grant_type", "refresh_token"), ("client_id", &cred.client), ("client_secret", &cred.secret),
            ("refresh_token", &cred.refresh),
        ]).finish();
        let response = self.http.post(self.token.clone()).header("Content-Type", "application/x-www-form-urlencoded")
            .body(body).send().await.map_err(|_| "network")?;
        match response.status().as_u16() {
            200..=299 => {},
            400 | 401 | 403 => return Err("auth"),
            _ => return Err("network"),
        }
        let data: Value = serde_json::from_slice(&bounded(response, 16_384).await?).map_err(|_| "network")?;
        data["access_token"].as_str().filter(|token| !token.is_empty()).map(str::to_owned).ok_or("auth")
    }

    fn file_url(&self, id: &str, action: Option<&str>) -> Url {
        let mut url = self.files.clone();
        {
            let mut path = url.path_segments_mut().unwrap();
            path.push(id);
            if let Some(action) = action { path.push(action); }
        }
        url
    }

    fn get(&self, url: Url, token: &str, folder: Option<&Folder>) -> reqwest::RequestBuilder {
        let request = self.http.get(url).bearer_auth(token);
        match folder.and_then(|folder| folder.resource_key.as_ref().map(|key| (&folder.id, key))) {
            Some((id, key)) => request.header("X-Goog-Drive-Resource-Keys", format!("{id}/{key}")),
            None => request,
        }
    }

    async fn metadata(&self, token: &str, id: &str, folder: Option<&Folder>) -> Result<Metadata> {
        if !valid_id(id) { return Err("input"); }
        let response = self.get(self.file_url(id, None), token, folder)
            .query(&[("fields", META), ("supportsAllDrives", "true")]).send().await.map_err(|_| "network")?;
        let meta: Metadata = serde_json::from_slice(&bounded(checked(response).await?, 64 * 1024).await?)
            .map_err(|_| "network")?;
        if meta.id != id || meta.trashed { return Err("access"); }
        Ok(meta)
    }

    pub(crate) async fn select(&self, token: &str, value: &str) -> Result<Folder> {
        let (id, resource_key) = folder_address(value)?;
        let mut folder = Folder { id, name: String::new(), resource_key, agents: BTreeSet::new() };
        let meta = self.metadata(token, &folder.id, Some(&folder)).await?;
        if meta.mime_type != FOLDER { return Err("folder"); }
        if !meta.capabilities.can_add_children { return Err("folder_write"); }
        folder.name = meta.name;
        Ok(folder)
    }

    /// Validate every ancestor on a path to the configured folder. A shortcut is never followed.
    async fn within(&self, token: &str, folder: &Folder, id: &str) -> Result<Metadata> {
        let meta = self.metadata(token, id, Some(folder)).await?;
        if meta.mime_type == SHORTCUT { return Err("access"); }
        if meta.id == folder.id { return Ok(meta); }
        let mut parents: VecDeque<_> = meta.parents.iter().cloned().collect();
        let mut seen = HashSet::from([meta.id.clone()]);
        while let Some(id) = parents.pop_front() {
            if id == folder.id { return Ok(meta); }
            if !seen.insert(id.clone()) { continue; }
            if seen.len() > 100 { break; }
            let parent = self.metadata(token, &id, Some(folder)).await?;
            if parent.mime_type == FOLDER { parents.extend(parent.parents); }
        }
        Err("access")
    }

    pub(crate) async fn list(&self, token: &str, folder: &Folder, id: Option<&str>, page: Option<&str>) -> Result<Output> {
        let id = id.unwrap_or(&folder.id);
        if self.within(token, folder, id).await?.mime_type != FOLDER { return Err("folder"); }
        let query = format!("'{id}' in parents and trashed = false and mimeType != '{SHORTCUT}'");
        let files = self.list_query(token, folder, &query, page).await?;
        if self.within(token, folder, id).await?.mime_type != FOLDER { return Err("folder"); }
        Ok(Output::Json(files))
    }

    async fn list_query(&self, token: &str, folder: &Folder, query: &str, page: Option<&str>) -> Result<Value> {
        let mut request = self.get(self.files.clone(), token, Some(folder)).query(&[
            ("q", query), ("fields", "nextPageToken,files(id,name,mimeType,webViewLink,size)"), ("pageSize", "50"),
            ("supportsAllDrives", "true"), ("includeItemsFromAllDrives", "true"),
        ]);
        if let Some(page) = page {
            if page.is_empty() || page.len() > 4096 { return Err("input"); }
            request = request.query(&[("pageToken", page)]);
        }
        let response = request.send().await.map_err(|_| "network")?;
        serde_json::from_slice(&bounded(checked(response).await?, 512 * 1024).await?).map_err(|_| "network")
    }

    pub(crate) async fn read(&self, token: &str, folder: &Folder, id: &str) -> Result<Output> {
        let meta = self.within(token, folder, id).await?;
        if !meta.capabilities.can_download || meta.mime_type == FOLDER { return Err("access"); }
        let export = match meta.mime_type.as_str() {
            DOC => Some("text/plain"),
            "application/vnd.google-apps.spreadsheet" => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            "application/vnd.google-apps.presentation" => Some("application/vnd.openxmlformats-officedocument.presentationml.presentation"),
            "application/vnd.google-apps.drawing" => Some("application/pdf"),
            mime if mime.starts_with("application/vnd.google-apps.") => return Err("format"),
            _ => None,
        };
        let request = if let Some(mime) = export {
            self.get(self.file_url(id, Some("export")), token, Some(folder)).query(&[("mimeType", mime)])
        } else {
            self.get(self.file_url(id, None), token, Some(folder)).query(&[("alt", "media"), ("supportsAllDrives", "true")])
        };
        let mime = export.unwrap_or(&meta.mime_type);
        let text = mime.starts_with("text/") || matches!(mime, "application/json" | "application/xml");
        let response = request.send().await.map_err(|_| "network")?;
        let bytes = bounded(checked(response).await?, if text { MAX_TEXT } else { MAX_FILE }).await?;
        // A file moved while the download was in flight is no longer available to the agent.
        self.within(token, folder, id).await?;
        let mut details = json!({"id": id, "name": meta.name, "mimeType": mime});
        if text {
            details["text"] = json!(String::from_utf8(bytes).map_err(|_| "format")?);
            Ok(Output::Json(details))
        } else {
            Ok(Output::File { details, uri: format!("gdrive://{id}"), mime: mime.into(), blob: STANDARD.encode(bytes) })
        }
    }

    pub(crate) async fn create(&self, token: &str, folder: &Folder, agent: &str, title: &str, text: &str, request: &str) -> Result<Output> {
        let title = title.trim();
        if title.is_empty() || title.len() > 600 || title.chars().any(char::is_control) || text.len() > MAX_TEXT || !valid_id(request) {
            return Err("input");
        }
        if !self.within(token, folder, &folder.id).await?.capabilities.can_add_children { return Err("folder_write"); }
        // A repeated agent call looks up its document before attempting another upload.
        let request = format!("{:x}", Sha256::digest(format!("{}\n{agent}\n{request}", folder.id)));
        let query = format!("'{}' in parents and trashed = false and appProperties has {{ key='mecodeRequest' and value='{request}' }}", folder.id);
        if let Some(file) = self.list_query(token, folder, &query, None).await?["files"].as_array().and_then(|files| files.first()) {
            return Ok(Output::Json(file.clone()));
        }
        let metadata = json!({"name": title, "parents": [&folder.id], "mimeType": DOC, "appProperties": {"mecodeRequest": request}});
        let boundary = format!("mecode-{}", uuid::Uuid::new_v4());
        let body = format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n--{boundary}\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n{text}\r\n--{boundary}--\r\n");
        let mut request = self.http.post(self.upload.clone()).bearer_auth(token)
            .query(&[("uploadType", "multipart"), ("supportsAllDrives", "true"), ("fields", "id,name,mimeType,webViewLink")])
            .header("Content-Type", format!("multipart/related; boundary={boundary}"));
        if let Some(key) = &folder.resource_key {
            request = request.header("X-Goog-Drive-Resource-Keys", format!("{}/{key}", folder.id));
        }
        let response = request.body(body).send().await.map_err(|_| "network")?;
        let file = serde_json::from_slice(&bounded(checked(response).await?, 64 * 1024).await?).map_err(|_| "network")?;
        Ok(Output::Json(file))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpListener};

    async fn fake(responses: Vec<String>) -> (Drive, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let mut drive = Drive::new().unwrap();
        drive.files = Url::parse(&format!("{base}/files")).unwrap();
        drive.upload = Url::parse(&format!("{base}/upload/files")).unwrap();
        drive.token = Url::parse(&format!("{base}/token")).unwrap();
        let handle = tokio::spawn(async move {
            let mut requests = Vec::new();
            for body in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = Vec::new();
                let mut buffer = [0; 4096];
                loop {
                    let size = socket.read(&mut buffer).await.unwrap();
                    assert!(size > 0);
                    bytes.extend_from_slice(&buffer[..size]);
                    let request = String::from_utf8_lossy(&bytes);
                    if let Some((headers, payload)) = request.split_once("\r\n\r\n") {
                        let length = headers.lines().find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap())
                        }).unwrap_or(0);
                        if payload.len() >= length { break; }
                    }
                }
                requests.push(String::from_utf8(bytes).unwrap());
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
            requests
        });
        (drive, handle)
    }

    fn folder() -> Folder {
        Folder { id: "picked".into(), name: "Work".into(), resource_key: None, agents: BTreeSet::new() }
    }

    fn metadata(id: &str, mime: &str, parents: &[&str]) -> String {
        json!({"id": id,"name": id,"mimeType":mime,"parents":parents,
            "capabilities":{"canAddChildren":true,"canDownload":true}}).to_string()
    }

    #[test]
    fn folder_links_are_validated_without_fetching_the_link() {
        assert_eq!(folder_address("https://drive.google.com/drive/u/1/folders/Work_1?resourcekey=key-2"), Ok(("Work_1".into(), Some("key-2".into()))));
        assert_eq!(folder_address("Work_1"), Ok(("Work_1".into(), None)));
        for value in ["root", "https://bad.example/drive/folders/Work_1", "https://drive.google.com@bad.example/drive/folders/Foo", "https://drive.google.com/open?id=X%27", "https://docs.google.com/document/d/Work_1/edit"] {
            assert_eq!(folder_address(value), Err("folder"));
        }
    }

    #[tokio::test]
    async fn folder_list_and_doc_export_follow_selected_ancestry() {
        let sub = metadata("nested", FOLDER, &["picked"]);
        let doc = metadata("allowed", DOC, &["nested"]);
        let (api, log) = fake(vec![metadata("picked", FOLDER, &[]), sub.clone(),
            json!({"files":[{"id":"allowed","name":"Notes"}],"nextPageToken":"more"}).to_string(),
            sub.clone(), doc.clone(), sub.clone(), "Meeting notes".into(), doc, sub]).await;
        let folder = api.select("fixture", "picked").await.unwrap();
        assert_eq!(folder.name, "picked");
        let Output::Json(list) = api.list("fixture", &folder, Some("nested"), None).await.unwrap() else { panic!("expected file list") };
        assert_eq!(list["nextPageToken"], "more");
        let Output::Json(read) = api.read("fixture", &folder, "allowed").await.unwrap() else { panic!("expected exported text") };
        assert_eq!(read["text"], "Meeting notes");
        let requests = log.await.unwrap();
        assert!(requests[2].starts_with("GET /files?q=%27nested%27+in+parents"));
        assert!(requests[6].starts_with("GET /files/allowed/export?mimeType=text%2Fplain"));
    }

    #[tokio::test]
    async fn outside_files_and_shortcuts_never_reach_content_endpoints() {
        let (api, log) = fake(vec![metadata("elsewhere", DOC, &["other"]), metadata("other", FOLDER, &[]),
            metadata("link", SHORTCUT, &["picked"])]).await;
        assert!(matches!(api.read("fixture", &folder(), "elsewhere").await, Err("access")));
        assert!(matches!(api.read("fixture", &folder(), "link").await, Err("access")));
        let requests = log.await.unwrap();
        assert_eq!(requests.len(), 3);
        assert!(requests.iter().all(|request| !request.contains("alt=media") && !request.contains("/export?")));
    }

    #[tokio::test]
    async fn moving_a_file_after_the_initial_check_hides_its_content() {
        let (api, log) = fake(vec![metadata("moving", DOC, &["picked"]), "Private text".into(),
            metadata("moving", DOC, &["other"]), metadata("other", FOLDER, &[])]).await;
        assert!(matches!(api.read("fixture", &folder(), "moving").await, Err("access")));
        assert_eq!(log.await.unwrap().len(), 4);
    }

    #[tokio::test]
    async fn moving_a_subfolder_after_the_initial_check_hides_its_listing() {
        let (api, log) = fake(vec![
            metadata("moving", FOLDER, &["picked"]),
            json!({"files":[{"id":"private","name":"Private notes"}]}).to_string(),
            metadata("moving", FOLDER, &["other"]),
            metadata("other", FOLDER, &[]),
        ]).await;
        assert!(matches!(api.list("fixture", &folder(), Some("moving"), None).await, Err("access")));
        assert!(log.await.unwrap()[1].starts_with("GET /files?q=%27moving%27+in+parents"));
    }

    #[tokio::test]
    async fn creates_only_a_new_doc_in_the_folder_and_finds_it_on_retry() {
        let created = json!({"id":"doc-id","name":"Brief","mimeType":DOC});
        let (api, log) = fake(vec![metadata("picked", FOLDER, &[]), json!({"files":[]}).to_string(), created.to_string(),
            metadata("picked", FOLDER, &[]), json!({"files":[created]}).to_string()]).await;
        for _ in 0..2 {
            let Output::Json(doc) = api.create("fixture", &folder(), "dot", "Brief", "Hello", "meeting-1").await.unwrap() else { panic!("expected document") };
            assert_eq!(doc["id"], "doc-id");
        }
        let requests = log.await.unwrap();
        assert_eq!(requests.iter().filter(|request| request.starts_with("POST")).count(), 1);
        assert!(requests[2].starts_with("POST /upload/files?uploadType=multipart"));
        assert!(requests[2].contains("multipart/related; boundary=mecode-") && requests[2].contains("\"parents\":[\"picked\"]"));
        assert!(requests[2].contains(DOC) && requests[2].contains("\r\nHello\r\n"));
        assert_eq!(requests[1].lines().next(), requests[4].lines().next());
    }
}
