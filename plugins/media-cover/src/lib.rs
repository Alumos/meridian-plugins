//! 动态封面 (`org.meridian.media-cover`): cover art for Meridian's media libraries,
//! rendered from each library's own posters and backdrops.
//!
//! Ported from wio-ki/MoviePilot-Plugins `mediacovergenerator` (GPL-3.0); see NOTICE.
//! Everything but `plugin` is plain Rust that never calls the host, so it is tested
//! natively; `plugin` reads settings and artwork and writes the covers back.

pub mod color;
pub mod encode;
pub mod raster;
pub mod render;
pub mod settings;
pub mod styles;
pub mod text;

#[cfg(target_arch = "wasm32")]
mod plugin {
    wit_bindgen::generate!({
        world: "library-plugin",
        path: "../../wit",
    });

    use base64::Engine;
    use exports::meridian::plugin::task::Guest as Task;
    use exports::meridian::plugin::ui_actions::Guest as UiActions;
    use meridian::plugin::host_assets::read_asset;
    use meridian::plugin::host_config::get_config;
    use meridian::plugin::host_http::{HttpRequest, send};
    use meridian::plugin::host_kv;
    use meridian::plugin::host_library::{self, LibraryArtwork, LibraryInfo};
    use meridian::plugin::host_log::log;
    use meridian::plugin::host_secrets::get_secret;
    use meridian::plugin::types::PluginError;
    use serde_json::Value;

    use crate::render::{self, Output};
    use crate::settings::{Server, Settings};
    use crate::styles::{Picture, StyleId};
    use crate::text::Fonts;

    struct MediaCover;

    fn err(code: &str, message: impl Into<String>) -> PluginError {
        PluginError {
            code: code.to_owned(),
            message: message.into(),
            retryable: false,
        }
    }

    fn decode(bytes: &[u8]) -> Result<image::RgbImage, PluginError> {
        image::load_from_memory(bytes)
            .map(|i| i.to_rgb8())
            .map_err(|e| err("IMAGE_DECODE", format!("图片解码失败：{e}")))
    }

    /// Picks and reads the artwork one cover needs.
    fn pictures(
        lib: &LibraryInfo,
        style: StyleId,
        output: Output,
    ) -> Result<Vec<Picture>, PluginError> {
        let items = host_library::list_artwork(&lib.id, 40)?;
        let posters = style.wants_posters();
        let fits = |a: &LibraryArtwork| {
            if posters {
                a.poster.is_some()
            } else {
                a.backdrop.is_some()
            }
        };
        // Titles with the kind of artwork the style shows first, then anything with art.
        let mut chosen: Vec<&LibraryArtwork> = items.iter().filter(|a| fits(a)).collect();
        chosen.extend(items.iter().filter(|a| !fits(a)));
        chosen.truncate(style.slots());

        let read =
            |id: &Option<String>, poster: bool| -> Result<Option<image::RgbImage>, PluginError> {
                match id {
                    Some(id) => Ok(Some(decode(&host_library::read_image(
                        id,
                        output.source_width(poster),
                    )?)?)),
                    None => Ok(None),
                }
            };
        chosen
            .into_iter()
            .map(|item| {
                Ok(if posters {
                    Picture {
                        poster: read(&item.poster, true)?,
                        backdrop: read(&item.backdrop, false)?,
                    }
                } else if item.backdrop.is_some() {
                    Picture {
                        poster: None,
                        backdrop: read(&item.backdrop, false)?,
                    }
                } else {
                    Picture {
                        poster: read(&item.poster, true)?,
                        backdrop: None,
                    }
                })
            })
            .collect()
    }

    fn rotation_turn() -> Result<usize, PluginError> {
        Ok(host_kv::get("rotation")?
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0))
    }

    fn generate() -> Result<String, PluginError> {
        let settings = Settings::parse(&get_config());
        let libraries: Vec<LibraryInfo> = host_library::list_libraries()?
            .into_iter()
            .filter(|l| settings.covers(&l.name))
            .collect();
        if libraries.is_empty() {
            return Err(err("NO_LIBRARY", "没有可生成封面的媒体库"));
        }
        let fonts = Fonts::load(|path| read_asset(path).map_err(|e| e.message))
            .map_err(|m| err("FONT", m))?;
        let external = match settings.push {
            Some(server) => Some((server, external_libraries(&settings, server)?)),
            None => None,
        };
        // Rotation moves one style per run; libraries within a run get different ones.
        let turn = if settings.style.is_none() {
            rotation_turn()?
        } else {
            0
        };

        let (mut done, mut failed, mut skipped) = (Vec::new(), Vec::new(), 0);
        for (n, lib) in libraries.iter().enumerate() {
            let style = settings
                .style
                .unwrap_or(StyleId::ALL[(turn + n) % StyleId::ALL.len()]);
            let result = (|| {
                let pics = pictures(lib, style, settings.output)?;
                if pics.is_empty() {
                    return Ok(false);
                }
                let title = settings.title(&lib.name, &lib.kind);
                let (bytes, mime) = render::render(&fonts, &pics, &title, style, settings.output)
                    .map_err(|m| err("RENDER", m))?;
                host_library::set_library_cover(&lib.id, mime, &bytes)?;
                if let Some((server, remote)) = &external {
                    push(&settings, *server, remote, &lib.name, mime, &bytes)?;
                }
                Ok::<_, PluginError>(true)
            })();
            match result {
                Ok(true) => done.push(format!("{}（{}）", lib.name, style.label())),
                Ok(false) => skipped += 1,
                Err(e) => {
                    log("warn", &format!("{} 封面生成失败：{}", lib.name, e.message));
                    failed.push(format!("{}：{}", lib.name, e.message));
                }
            }
        }
        if settings.style.is_none() {
            host_kv::set("rotation", (turn + 1).to_string().as_bytes())?;
        }
        if done.is_empty() {
            return Err(match failed.is_empty() {
                true => err("NO_ARTWORK", "媒体库里还没有海报或剧照"),
                false => err("ALL_FAILED", failed.join("；")),
            });
        }
        let mut message = format!("已更新 {} 个封面：{}", done.len(), done.join("、"));
        if !failed.is_empty() {
            message.push_str(&format!("；{} 个失败：{}", failed.len(), failed.join("；")));
        }
        if skipped > 0 {
            message.push_str(&format!("；{skipped} 个媒体库还没有海报或剧照，已跳过"));
        }
        Ok(message)
    }

    // ------------------------------------------------------------ Emby / Jellyfin

    fn call(
        settings: &Settings,
        server: Server,
        method: &str,
        path: &str,
        body: Option<(&str, Vec<u8>)>,
    ) -> Result<Vec<u8>, PluginError> {
        if settings.server_url.is_empty() {
            return Err(err("NOT_CONFIGURED", "请先填写媒体服务器地址"));
        }
        let key = get_secret("server_api_key")?
            .ok_or_else(|| err("NOT_CONFIGURED", "请先填写媒体服务器的 API 密钥"))?;
        let (url, mut headers) = match server {
            Server::Emby => (
                format!("{}/emby{path}", settings.server_url),
                vec![("X-Emby-Token".to_owned(), key)],
            ),
            Server::Jellyfin => (
                format!("{}{path}", settings.server_url),
                vec![(
                    "Authorization".to_owned(),
                    format!("MediaBrowser Token=\"{key}\""),
                )],
            ),
        };
        let body = body.map(|(content_type, bytes)| {
            headers.push(("Content-Type".to_owned(), content_type.to_owned()));
            bytes
        });
        let resp = send(&HttpRequest {
            method: method.to_owned(),
            url,
            headers,
            body,
            timeout_ms: Some(15_000),
        })?;
        match resp.status {
            200..=299 => Ok(resp.body),
            401 | 403 => Err(err("AUTH", "媒体服务器拒绝了 API 密钥")),
            status => Err(err("SERVER", format!("媒体服务器返回 {status}"))),
        }
    }

    /// (name, item id) of each library on the server.
    fn external_libraries(
        settings: &Settings,
        server: Server,
    ) -> Result<Vec<(String, String)>, PluginError> {
        let body = call(settings, server, "GET", "/Library/VirtualFolders", None)?;
        let value: Value = serde_json::from_slice(&body)
            .map_err(|_| err("SERVER", "媒体服务器返回的媒体库列表无法解析"))?;
        let items = value
            .get("Items")
            .unwrap_or(&value)
            .as_array()
            .cloned()
            .unwrap_or_default();
        Ok(items
            .iter()
            .filter_map(|i| {
                let name = i.get("Name")?.as_str()?.to_owned();
                let id = i.get("ItemId").or_else(|| i.get("Id"))?;
                Some((
                    name,
                    id.as_str().map_or_else(|| id.to_string(), str::to_owned),
                ))
            })
            .collect())
    }

    fn push(
        settings: &Settings,
        server: Server,
        remote: &[(String, String)],
        name: &str,
        mime: &str,
        bytes: &[u8],
    ) -> Result<(), PluginError> {
        let Some((_, id)) = remote.iter().find(|(n, _)| n == name) else {
            log(
                "info",
                &format!("媒体服务器上没有名为「{name}」的媒体库，跳过同步"),
            );
            return Ok(());
        };
        // Emby only keeps an uploaded GIF animated when it is labelled PNG.
        let content_type = if server == Server::Emby && mime == "image/gif" {
            "image/png"
        } else {
            mime
        };
        let body = base64::engine::general_purpose::STANDARD
            .encode(bytes)
            .into_bytes();
        call(
            settings,
            server,
            "POST",
            &format!("/Items/{id}/Images/Primary"),
            Some((content_type, body)),
        )?;
        Ok(())
    }

    impl UiActions for MediaCover {
        fn handle_action(action_id: String, _payload_json: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "generate" => generate(),
                "test" => {
                    let settings = Settings::parse(&get_config());
                    let server = settings
                        .push
                        .ok_or_else(|| err("NOT_CONFIGURED", "请先选择要同步的媒体服务器"))?;
                    Ok(format!(
                        "连接成功，服务器上有 {} 个媒体库",
                        external_libraries(&settings, server)?.len()
                    ))
                }
                other => Err(err("UNKNOWN_ACTION", format!("不支持的操作：{other}"))),
            }
        }
    }

    impl Task for MediaCover {
        fn run_scheduled(_trigger_kind: String) -> Result<String, PluginError> {
            generate()
        }
    }

    export!(MediaCover);
}
