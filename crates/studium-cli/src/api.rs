#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use studium_core::{ItemId, ItemKind, LibraryCommand, LibraryId};
use studium_graph::KnowledgeGraph;
use studium_store::Store;
use tiny_http::{Method, Response, Server, StatusCode};

pub fn serve(
    mut store: Store,
    library: LibraryId,
    addr: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::http(addr).map_err(|error| format!("could not bind {addr}: {error}"))?;
    println!("studium local API listening on http://{addr}");
    for mut request in server.incoming_requests() {
        let method = request.method().clone();
        let url = request.url().to_owned();
        let mut body = String::new();
        if matches!(method, Method::Post | Method::Put | Method::Patch) {
            if let Err(error) = request.as_reader().read_to_string(&mut body) {
                let response = error_response(
                    StatusCode(400),
                    format!("could not read request body: {error}"),
                );
                let _ = request.respond(response);
                continue;
            }
        }
        let response = handle(&mut store, library, &method, &url, &body);
        let _ = request.respond(response);
    }
    Ok(())
}

fn handle(
    store: &mut Store,
    library: LibraryId,
    method: &Method,
    url: &str,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let query = parse_query(query);
    match (method, path) {
        (Method::Get, "/api/health") => json_response(
            StatusCode(200),
            serde_json::json!({ "ok": true, "service": "studium", "version": env!("CARGO_PKG_VERSION") }),
        ),
        (Method::Get, "/api/items") => {
            let limit = query
                .get("limit")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(1_000);
            match store.list_items(limit) {
                Ok(mut items) => {
                    items.retain(|item| {
                        !matches!(
                            item.kind,
                            ItemKind::Annotation | ItemKind::Attachment | ItemKind::Note
                        )
                    });
                    json_response(
                        StatusCode(200),
                        serde_json::to_value(items).unwrap_or_default(),
                    )
                }
                Err(error) => error_response(StatusCode(500), error.to_string()),
            }
        }
        (Method::Get, "/api/search") => {
            let text = query.get("q").cloned().unwrap_or_default();
            let limit = query
                .get("limit")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(20);
            match store.search(&text, limit) {
                Ok(items) => json_response(
                    StatusCode(200),
                    serde_json::to_value(items).unwrap_or_default(),
                ),
                Err(error) => error_response(StatusCode(500), error.to_string()),
            }
        }
        (Method::Get, "/api/workspaces") => match store.workspaces(library) {
            Ok(workspaces) => json_response(
                StatusCode(200),
                serde_json::to_value(workspaces).unwrap_or_default(),
            ),
            Err(error) => error_response(StatusCode(500), error.to_string()),
        },
        (Method::Post, "/api/commands") => match serde_json::from_str::<LibraryCommand>(body) {
            Ok(command) => match store.apply(command) {
                Ok(event) => json_response(
                    StatusCode(200),
                    serde_json::to_value(event).unwrap_or_default(),
                ),
                Err(error) => error_response(StatusCode(400), error.to_string()),
            },
            Err(error) => error_response(
                StatusCode(400),
                format!("invalid LibraryCommand JSON: {error}"),
            ),
        },
        (Method::Get, path) if path.starts_with("/api/item/") => {
            let Some(item_id) = path
                .strip_prefix("/api/item/")
                .and_then(|id| ItemId::parse(id).ok())
            else {
                return error_response(StatusCode(400), "invalid item id");
            };
            match store.item(item_id) {
                Ok(Some(item)) => json_response(
                    StatusCode(200),
                    serde_json::to_value(item).unwrap_or_default(),
                ),
                Ok(None) => error_response(StatusCode(404), "item not found"),
                Err(error) => error_response(StatusCode(500), error.to_string()),
            }
        }
        (Method::Get, path) if path.starts_with("/api/graph/") => {
            let Some(item_id) = path
                .strip_prefix("/api/graph/")
                .and_then(|id| ItemId::parse(id).ok())
            else {
                return error_response(StatusCode(400), "invalid item id");
            };
            let depth = query
                .get("depth")
                .and_then(|value| value.parse::<u8>().ok())
                .unwrap_or(1);
            match store.graph_edges(item_id) {
                Ok(edges) => {
                    let neighborhood =
                        KnowledgeGraph::new(edges.clone()).neighborhood(item_id, depth);
                    let external = store.external_works_for_item(item_id).unwrap_or_default();
                    json_response(
                        StatusCode(200),
                        serde_json::json!({
                            "edges": edges,
                            "neighborhood": neighborhood,
                            "externalWorks": external,
                        }),
                    )
                }
                Err(error) => error_response(StatusCode(500), error.to_string()),
            }
        }
        _ => error_response(StatusCode(404), "route not found"),
    }
}

fn parse_query(query: &str) -> BTreeMap<String, String> {
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .filter_map(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            Some((url_decode(key), url_decode(value)))
        })
        .collect()
}

fn url_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = &value[index + 1..index + 3];
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    decoded.push(byte);
                    index += 3;
                } else {
                    decoded.push(bytes[index]);
                    index += 1;
                }
            }
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn json_response(
    status: StatusCode,
    value: serde_json::Value,
) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(value.to_string())
        .with_status_code(status)
        .with_header(
            "Content-Type: application/json; charset=utf-8"
                .parse::<tiny_http::Header>()
                .expect("valid content type"),
        )
}

fn error_response(
    status: StatusCode,
    message: impl Into<String>,
) -> Response<std::io::Cursor<Vec<u8>>> {
    json_response(status, serde_json::json!({ "error": message.into() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_decoding_handles_percent_and_plus() {
        let query = parse_query("q=memory+safety%20research&limit=5");
        assert_eq!(
            query.get("q").map(String::as_str),
            Some("memory safety research")
        );
        assert_eq!(query.get("limit").map(String::as_str), Some("5"));
    }
}
