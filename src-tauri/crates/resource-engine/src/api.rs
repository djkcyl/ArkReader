use crate::{engine::Engine, error::Error};
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

pub struct ApiError(anyhow::Error, StatusCode);
impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        Self(error, StatusCode::CONFLICT)
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut value = json!({"detail":self.0.to_string()});
        if let Some(Error::UnsupportedScript(report)) = self.0.downcast_ref::<Error>() {
            value["compatibility"] = json!(report);
        }
        (self.1, Json(value)).into_response()
    }
}
type Result<T> = std::result::Result<T, ApiError>;
type Shared = State<Arc<Engine>>;

pub fn router(engine: Arc<Engine>) -> Router {
    Router::new()
        .route(
            "/api/health",
            get(|| async { Json(json!({"ready":true,"native":true})) }),
        )
        .route("/api/status", get(status))
        .route("/api/resource-source", post(select_source))
        .route("/api/resource-versions/{source}", get(source_version))
        .route("/api/initial-setup", post(initial_setup))
        .route("/api/storage", get(storage))
        .route("/api/resource-memory", get(resource_memory))
        .route("/api/resources/release", post(release_resources))
        .route("/api/import", post(initialize))
        .route("/api/storage/cleanup", post(clear))
        .route("/api/catalog", get(catalog))
        .route("/api/search", post(search))
        .route("/api/search/release", post(release_search))
        .route("/api/search/pause", post(pause_search))
        .route("/api/native-catalog", get(native_catalog))
        .route("/api/native-catalog/prepare", post(prepare_native_catalog))
        .route("/api/profile", get(profile))
        .route("/api/ui-resources", get(ui_resources))
        .route("/api/filter-profile", get(filters))
        .route("/api/blocker-profile", get(blocker))
        .route("/api/catalog-art/{id}", get(cover))
        .route("/api/home-music", get(music))
        .route("/api/chapter-music", get(chapter_music))
        .route(
            "/api/chapter-music/{id}/prepare",
            post(prepare_chapter_music),
        )
        .route("/api/home-music/{id}/prepare", post(prepare_music))
        .route("/api/home-music/operations/{id}", get(operation))
        .route("/api/home-music/operations/{id}/cancel", post(cancel))
        .route("/api/prepare", post(prepare))
        .route("/api/story/{*story}", get(story))
        .route("/api/story-script/{*story}", get(story_script))
        .route("/api/operations/{id}", get(operation))
        .route("/api/operations/{id}/cancel", post(cancel))
        .route("/api/story-cache", get(cache_status).post(cache_stories))
        .route("/media/{*name}", get(media))
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(axum::middleware::map_response_with_state(
            engine.clone(),
            media_urls,
        ))
        .with_state(engine)
}
pub(crate) async fn media_urls(State(engine): Shared, response: Response) -> Response {
    let base = engine.movie_base.get().map(String::as_str).unwrap_or("");
    if base.is_empty() && !cfg!(target_os = "emscripten") {
        return response;
    }
    if !response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|s| s.to_str().ok())
        .is_some_and(|s| s.starts_with("application/json"))
    {
        return response;
    }
    let (parts, body) = response.into_parts();
    match axum::body::to_bytes(body, 64 * 1024 * 1024).await {
        Ok(bytes) => {
            let mut data: Value = match serde_json::from_slice(&bytes) {
                Ok(v) => v,
                Err(_) => return Response::from_parts(parts, Body::from(bytes)),
            };
            fn rewrite(v: &mut Value, base: &str) {
                match v {
                    Value::String(s) if s.starts_with("/media/") => {
                        let name = s.trim_start_matches("/media/");
                        let suffix = if cfg!(target_os = "emscripten")
                            && crate::ui::builtin::contains(name)
                        {
                            format!("?interface={}", crate::ui::builtin::MANIFEST.sha256)
                        } else {
                            String::new()
                        };
                        *s = format!("{base}/media/{name}{suffix}")
                    }
                    Value::Object(o) => o.values_mut().for_each(|v| rewrite(v, base)),
                    Value::Array(a) => a.iter_mut().for_each(|v| rewrite(v, base)),
                    _ => {}
                }
            }
            rewrite(&mut data, base);
            let bytes = serde_json::to_vec(&data).unwrap();
            let mut parts = parts;
            parts
                .headers
                .insert(header::CONTENT_LENGTH, bytes.len().into());
            Response::from_parts(parts, Body::from(bytes))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn status(State(engine): Shared) -> Result<Json<Value>> {
    Ok(Json(engine.status().await?))
}
async fn resource_memory(State(engine): Shared) -> Json<Value> {
    Json(engine.store.memory())
}
#[derive(Deserialize)]
struct ReleaseResources {
    id: String,
}
async fn release_resources(
    State(engine): Shared,
    Json(body): Json<ReleaseResources>,
) -> Json<Value> {
    engine.release_resources(&body.id);
    Json(engine.store.memory())
}
#[derive(Deserialize)]
struct SelectSource {
    source: crate::source::Origin,
    #[serde(default, rename = "historicalResources")]
    historical_resources: Option<bool>,
}
async fn source_version(Path(origin): Path<crate::source::Origin>) -> Result<Json<Value>> {
    let cancel = tokio_util::sync::CancellationToken::new();
    let timeout = std::time::Duration::from_secs(12);
    let version = match origin {
        crate::source::Origin::Official => {
            crate::source::official_version(timeout, &cancel).await?
        }
        crate::source::Origin::Prts => crate::prts::latest_version(timeout, &cancel).await?,
    };
    Ok(Json(
        json!({"source":origin,"resourceVersion":version.resource_version,"clientVersion":version.client_version,
        "checkedAt":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()}),
    ))
}
async fn initial_setup(
    State(engine): Shared,
    Json(body): Json<SelectSource>,
) -> Result<Json<Value>> {
    engine.complete_setup(body.source, body.historical_resources)?;
    Ok(Json(json!({"configured":true})))
}
async fn select_source(
    State(engine): Shared,
    Json(body): Json<SelectSource>,
) -> Result<Json<Value>> {
    engine.configure_source(body.source, body.historical_resources)?;
    Ok(Json(json!({"source": body.source})))
}
async fn storage(
    State(engine): Shared,
    Query(query): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>> {
    Ok(Json(
        engine
            .storage(query.get("scan").is_none_or(|s| s != "false"))
            .await?,
    ))
}
async fn initialize(State(engine): Shared) -> Result<Json<Value>> {
    Ok(Json(engine.start(false)?.snapshot(false)))
}
async fn clear(
    State(engine): Shared,
    Json(body): Json<crate::storage::Cleanup>,
) -> Result<Json<Value>> {
    Ok(Json(engine.start_cleanup(body).await?.snapshot(false)))
}
async fn catalog(State(engine): Shared) -> Result<Json<Value>> {
    let current = engine.current().await?;
    let mut value = serde_json::to_value(&current.base.catalog).map_err(anyhow::Error::from)?;
    if let Some(groups) = value["groups"].as_array_mut() {
        for group in groups {
            let available = group["id"]
                .as_str()
                .is_some_and(|id| current.base.covers.contains_key(id));
            group["hasCover"] = available.into();
            if let Some(source) = group["id"]
                .as_str()
                .and_then(|id| current.base.cover_sources.get(id))
            {
                group["coverSource"] = source.clone().into();
            }
        }
    }
    Ok(Json(value))
}
async fn search(
    State(engine): Shared,
    Json(body): Json<crate::search::Query>,
) -> Result<Json<Value>> {
    Ok(Json(engine.start_search(body).await?.snapshot(false)))
}
async fn release_search(State(engine): Shared) -> Result<Json<Value>> {
    engine.current().await?.search.release_idle();
    Ok(Json(json!({"released":true})))
}
async fn pause_search(State(engine): Shared) -> Result<Json<Value>> {
    Ok(Json(engine.pause_search_index().await?))
}
async fn profile(State(engine): Shared) -> Result<Json<Value>> {
    Ok(Json(engine.current().await?.base.profile.clone()))
}
async fn ui_resources(State(_engine): Shared) -> Result<Json<Value>> {
    #[cfg(feature = "interface-export")]
    {
        let current = _engine.current().await?;
        let assets = current
            .base
            .files
            .iter()
            .filter_map(|file| {
                let name = file.strip_prefix("media/")?;
                if !name.starts_with("native-") {
                    return None;
                }
                let (kind, bytes) = match _engine.store.resource(name)? {
                    crate::media::Resource::Image(p) => {
                        ("image", u64::from(p.width()) * u64::from(p.height()) * 4)
                    }
                    crate::media::Resource::Bytes(b) if name.ends_with(".json") => {
                        ("json", b.len() as u64)
                    }
                    crate::media::Resource::Region(r)
                        if name.ends_with(".ttf") || name.ends_with(".otf") =>
                    {
                        ("font", r.len())
                    }
                    _ => return None,
                };
                Some(json!({"name":name,"url":format!("/media/{name}"),"kind":kind,"bytes":bytes}))
            })
            .collect::<Vec<_>>();
        Ok(Json(
            json!({"identity":current.content_key,"assets":assets}),
        ))
    }
    #[cfg(not(feature = "interface-export"))]
    {
        let interface = &crate::ui::builtin::MANIFEST;
        let assets = interface
            .assets
            .iter()
            .filter(|item| {
                item["name"].as_str().is_some_and(|name| {
                    name.starts_with("native-") && name != "native-catalog-layout.json"
                })
            })
            .cloned()
            .collect::<Vec<_>>();
        Ok(Json(json!({"identity":interface.sha256,"assets":assets})))
    }
}
async fn native_catalog(State(engine): Shared) -> Result<Json<Value>> {
    let data = engine.native_catalog(&engine.current().await?).await?;
    Ok(Json(
        serde_json::to_value(data.as_ref()).map_err(anyhow::Error::from)?,
    ))
}
async fn prepare_native_catalog(
    State(engine): Shared,
    Json(body): Json<crate::native_catalog::Request>,
) -> Result<Json<Value>> {
    Ok(Json(
        engine.start_native_catalog(body).await?.snapshot(false),
    ))
}
async fn filters(State(engine): Shared) -> Result<Json<Value>> {
    Ok(Json(engine.current().await?.base.filters.clone()))
}
async fn blocker(State(engine): Shared) -> Result<Json<Value>> {
    Ok(Json(engine.current().await?.base.blocker.clone()))
}
async fn music(State(engine): Shared) -> Result<Json<Value>> {
    let current = engine.current().await?;
    let music = &current.base.music;
    Ok(Json(json!({
        "version":current.index.source.version,
        "default":music.default,
        "tracks":music.tracks.iter().map(|t|json!({"id":t.id,"name":t.name,"backgrounds":t.backgrounds})).collect::<Vec<_>>()
    })))
}
async fn prepare_music(State(engine): Shared, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(engine.start_music(id).await?.snapshot(false)))
}
async fn chapter_music(State(engine): Shared) -> Result<Json<Value>> {
    let current = engine.current().await?;
    Ok(Json(
        json!({"version":current.index.source.version,"tracks":*engine.chapter_music(&current).await?}),
    ))
}
async fn prepare_chapter_music(
    State(engine): Shared,
    Path(id): Path<String>,
    Json(request): Json<crate::chapter_music::Request>,
) -> Result<Json<Value>> {
    Ok(Json(
        engine
            .start_chapter_music(id, request)
            .await?
            .snapshot(false),
    ))
}
#[derive(Deserialize)]
struct Prepare {
    story: String,
}
async fn prepare(State(engine): Shared, Json(body): Json<Prepare>) -> Result<Json<Value>> {
    Ok(Json(engine.start_story(body.story).await?.snapshot(false)))
}
async fn story(State(engine): Shared, Path(id): Path<String>) -> Result<Json<Value>> {
    let job = engine.start_story(id).await?;
    while job.running() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let value = job.snapshot(true);
    if let Some(result) = value.get("result") {
        return Ok(Json(result.clone()));
    }
    Err(ApiError(
        anyhow::anyhow!(value["error"]
            .as_str()
            .unwrap_or("剧情准备已取消。")
            .to_owned()),
        StatusCode::CONFLICT,
    ))
}
async fn story_script(State(engine): Shared, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(engine.story_script(&id).await?))
}
async fn operation(State(engine): Shared, Path(id): Path<String>) -> Result<Json<Value>> {
    let job = engine.jobs.get(&id).ok_or_else(|| {
        ApiError(
            anyhow::anyhow!("任务已过期，请重新尝试。"),
            StatusCode::NOT_FOUND,
        )
    })?;
    let mut value = job.snapshot(true);
    if value["state"] == "completed" && value["result"].is_object() && engine.store.has_lease(&id) {
        value["result"]["_resourceLease"] = id.into();
    }
    Ok(Json(value))
}
async fn cancel(State(engine): Shared, Path(id): Path<String>) -> Result<Json<Value>> {
    let state = engine.cancel_job(&id)?;
    engine.release_resources(&id);
    Ok(Json(state))
}
async fn cache_status(State(engine): Shared) -> Result<Json<Value>> {
    Ok(Json(engine.cache_status().await?))
}
#[derive(Deserialize)]
struct CacheRequest {
    stories: Vec<String>,
}
async fn cache_stories(
    State(engine): Shared,
    Json(body): Json<CacheRequest>,
) -> Result<Json<Value>> {
    Ok(Json(
        engine.start_cache(body.stories).await?.snapshot(false),
    ))
}

async fn cover(
    State(engine): Shared,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    let current = engine.current().await?;
    let image = current.base.covers.get(&id).ok_or_else(|| {
        ApiError(
            anyhow::anyhow!("此章节没有回顾封面。"),
            StatusCode::NOT_FOUND,
        )
    })?;
    let name = image
        .url
        .strip_prefix("/media/")
        .ok_or_else(|| anyhow::anyhow!("Invalid cover URL"))?;
    serve_media(&engine, name, &headers).await
}
async fn media(
    State(engine): Shared,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    serve_media(&engine, &name, &headers).await
}

pub async fn serve_media(engine: &Engine, name: &str, headers: &HeaderMap) -> Result<Response> {
    Ok(crate::media_response::serve(engine, name, headers).await?)
}
