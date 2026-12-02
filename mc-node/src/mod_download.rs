//! 0.8.7：模组下载。
//! 搜索走 Modrinth 公开 API（CurseForge 需要个人 API Key，面板不内置密钥），
//! 文件下载复用本机的 /fetch 桥；安装目录由面板在下载前明确选择，
//! 所有路径都限制在所选实例目录内。

use crate::http::{Request, Response};
use crate::json::{self, Json};
use crate::manager::NodeState;
use crate::{files, net};
use std::fs;
use std::path::Path;

const API: &str = "https://api.modrinth.com/v2";

fn text(value: Option<&Json>) -> String {
    value.and_then(Json::as_str).unwrap_or("").to_owned()
}

fn num(value: Option<&Json>) -> f64 {
    value.and_then(Json::as_f64).unwrap_or(0.0)
}

/// GET /api/mod-download/search?query=&loader=&version=
pub fn search(request: &Request) -> Response {
    let query = request.param("query").unwrap_or_default();
    let loader = request.param("loader").unwrap_or_else(|| "fabric".into());
    let mut facets = String::from("[[\"project_type:mod\"]]");
    if loader == "fabric" || loader == "forge" || loader == "neoforge" {
        facets = format!("[[\"project_type:mod\"],[\"categories:{loader}\"]]");
    }
    let url = format!(
        "{API}/search?query={}&limit=20&facets={}",
        net::percent_encode(&query),
        net::percent_encode(&facets)
    );
    match net::fetch_json(&url, 30) {
        Ok(data) => {
            let mut rows = Vec::new();
            if let Some(hits) = data.get("hits").and_then(Json::as_array) {
                for hit in hits {
                    let mut row = Json::obj();
                    row.set("id", Json::Str(text(hit.get("project_id"))));
                    row.set("slug", Json::Str(text(hit.get("slug"))));
                    row.set("title", Json::Str(text(hit.get("title"))));
                    row.set("description", Json::Str(text(hit.get("description"))));
                    row.set("icon_url", Json::Str(text(hit.get("icon_url"))));
                    row.set("downloads", Json::Num(num(hit.get("downloads"))));
                    // 0.9.4：卡片要显示作者、关注数、更新时间与标签，和 Modrinth 列表一致。
                    row.set("author", Json::Str(text(hit.get("author"))));
                    row.set("follows", Json::Num(num(hit.get("follows"))));
                    row.set("updated", Json::Str(text(hit.get("date_modified"))));
                    row.set("client_side", Json::Str(text(hit.get("client_side"))));
                    row.set("server_side", Json::Str(text(hit.get("server_side"))));
                    let mut categories = Vec::new();
                    if let Some(list) = hit.get("categories").and_then(Json::as_array) {
                        for item in list {
                            let name = text(Some(item));
                            if !name.is_empty() {
                                categories.push(Json::Str(name));
                            }
                        }
                    }
                    row.set("categories", Json::Arr(categories));
                    row.set("source", Json::Str("Modrinth".into()));
                    rows.push(row);
                }
            }
            Response::json(
                200,
                &crate::json! {
                    "ok" => true,
                    "source" => "Modrinth",
                    "query" => query.as_str(),
                    "count" => rows.len() as f64,
                    "mods" => Json::Arr(rows)
                },
            )
        }
        Err(error) => Response::error(502, &error),
    }
}

/// GET /api/mod-download/versions?project=&loader=&version=
pub fn versions(request: &Request) -> Response {
    let project = request.param("project").unwrap_or_default();
    if project.is_empty() {
        return Response::error(400, "缺少模组 ID");
    }
    let loader = request.param("loader").unwrap_or_else(|| "fabric".into());
    let game = request.param("version").unwrap_or_default();
    let url = format!("{API}/project/{}/version", net::percent_encode(&project));
    match net::fetch_json(&url, 30) {
        Ok(data) => {
            let mut rows = Vec::new();
            if let Some(all) = data.as_array() {
                for item in all {
                    let loaders = item.get("loaders").and_then(Json::as_array);
                    let games = item.get("game_versions").and_then(Json::as_array);
                    let loader_ok = loaders
                        .map(|list| list.iter().any(|v| v.as_str().unwrap_or("") == loader))
                        .unwrap_or(false);
                    let game_ok = game.is_empty()
                        || games
                            .map(|list| list.iter().any(|v| v.as_str().unwrap_or("") == game))
                            .unwrap_or(false);
                    if !loader_ok || !game_ok {
                        continue;
                    }
                    let files = item.get("files").and_then(Json::as_array);
                    let Some(file) = files
                        .and_then(|list| list.iter().find(|f| f.get("primary").and_then(Json::as_bool).unwrap_or(false)))
                        .or_else(|| files.and_then(|list| list.first()))
                    else {
                        continue;
                    };
                    let mut row = Json::obj();
                    row.set("id", Json::Str(text(item.get("id"))));
                    row.set("name", Json::Str(text(item.get("name"))));
                    row.set("version", Json::Str(text(item.get("version_number"))));
                    row.set("filename", Json::Str(text(file.get("filename"))));
                    row.set("url", Json::Str(text(file.get("url"))));
                    row.set("size", Json::Num(num(file.get("size"))));
                    rows.push(row);
                }
            }
            Response::json(
                200,
                &crate::json! {
                    "ok" => true,
                    "count" => rows.len() as f64,
                    "versions" => Json::Arr(rows)
                },
            )
        }
        Err(error) => Response::error(502, &error),
    }
}

/// POST /api/mod-download/install
/// body: { instance, path, url, filename }
pub fn install(state: &NodeState, request: &Request) -> Response {
    let Ok(body) = json::parse(&request.body) else {
        return Response::error(400, "请求体不是合法 JSON");
    };
    let instance = text(body.get("instance"));
    if instance.is_empty() || !state.instances.contains_key(&instance) {
        return Response::error(404, "实例不存在");
    }
    let relative = {
        let value = text(body.get("path"));
        if value.is_empty() { "mods".to_owned() } else { value }
    };
    let filename = text(body.get("filename"));
    if filename.is_empty()
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
    {
        return Response::error(400, "文件名不合法");
    }
    let url = text(body.get("url"));
    if !url.starts_with("https://") {
        return Response::error(400, "下载链接必须是 HTTPS");
    }
    let root = state.instance_dir(&instance);
    if let Err(error) = fs::create_dir_all(&root) {
        return Response::error(500, &format!("创建实例目录失败: {error}"));
    }
    let dir = match files::resolve(&root, &relative) {
        Ok(path) => path,
        Err(error) => return Response::error(400, &error),
    };
    if let Err(error) = fs::create_dir_all(&dir) {
        return Response::error(500, &format!("创建下载目录失败: {error}"));
    }
    let dest = dir.join(&filename);
    match net::fetch_file(&url, &dest, 300) {
        Ok(size) => {
            let shown = relative.strip_suffix('/').unwrap_or(&relative);
            Response::json(
                200,
                &crate::json! {
                    "ok" => true,
                    "file" => filename.as_str(),
                    "path" => shown,
                    "size" => size as f64,
                    "instance" => instance.as_str()
                },
            )
        }
        Err(error) => Response::error(502, &error),
    }
}

/// 面板里展示的可选目录（仅做限制说明，不暴露绝对路径）。
pub fn targets(state: &NodeState) -> Response {
    let mut rows = Vec::new();
    for (id, instance) in &state.instances {
        let mut row = Json::obj();
        row.set("id", Json::Str(id.clone()));
        row.set("name", Json::Str(instance.meta.name.clone()));
        row.set("engine", Json::Str(instance.meta.engine.clone()));
        row.set(
            "mods_dir",
            Json::Str(
                if instance.meta.engine == crate::fabric::HORIZON_ENGINE {
                    crate::mods::DIR
                } else {
                    "mods"
                }
                .into(),
            ),
        );
        rows.push(row);
    }
    Response::json(200, &crate::json! { "ok" => true, "instances" => Json::Arr(rows) })
}

/// 供 UI 校验：路径必须留在实例目录内。
pub fn validate_target(root: &Path, relative: &str) -> Result<std::path::PathBuf, String> {
    files::resolve(root, relative)
}
