use super::*;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;

pub(super) fn router(server: Server) -> Router {
    Router::new()
        .route(
            GLOBAL_ENDPOINT,
            post(handle_global).get(no_stream).delete(no_stream),
        )
        .route(ENDPOINT, post(handle).get(no_stream).delete(no_stream))
        .layer(DefaultBodyLimit::max(MAX_MESSAGE_BYTES))
        .with_state(server)
}

fn authorize(server: &Server, headers: &HeaderMap) -> Result<(), StatusCode> {
    let presented = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let expected = &server.inner.token;
    if expected.is_empty()
        || presented.len() != expected.len()
        || presented
            .bytes()
            .zip(expected.bytes())
            .fold(0_u8, |diff, (a, b)| diff | (a ^ b))
            != 0
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    // This native-client endpoint does not accept browser-origin requests.
    if headers.contains_key(header::ORIGIN) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(())
}

async fn no_stream(State(server): State<Server>, headers: HeaderMap) -> Response {
    if let Err(status) = authorize(&server, &headers) {
        return status.into_response();
    }
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RpcRequest {
    jsonrpc: String,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default = "empty_object")]
    params: Value,
}
fn empty_object() -> Value {
    json!({})
}

fn error(id: Value, code: i32, message: &str) -> Response {
    Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})).into_response()
}

async fn handle(
    State(server): State<Server>,
    Path(workspace): Path<String>,
    headers: HeaderMap,
    host: Option<axum::Extension<HostCall>>,
    bytes: Bytes,
) -> Response {
    handle_request(
        server,
        Some(workspace),
        headers,
        host.map_or_else(HostCall::default, |value| value.0),
        bytes,
    )
    .await
}

async fn handle_global(State(server): State<Server>, headers: HeaderMap, bytes: Bytes) -> Response {
    handle_request(server, None, headers, HostCall::default(), bytes).await
}

async fn handle_request(
    server: Server,
    workspace: Option<String>,
    headers: HeaderMap,
    host: HostCall,
    bytes: Bytes,
) -> Response {
    if let Err(status) = authorize(&server, &headers) {
        return status.into_response();
    }
    if workspace
        .as_ref()
        .is_some_and(|workspace| !server.workspace_exists(workspace))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .is_none_or(|h| h.split(';').next().unwrap_or_default().trim() != "application/json")
    {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    if headers
        .get("mcp-protocol-version")
        .is_some_and(|h| h != PROTOCOL_VERSION && h != "2025-06-18")
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return error(Value::Null, -32700, "Invalid JSON"),
    };
    let request: RpcRequest = match serde_json::from_value(value) {
        Ok(request) => request,
        Err(_) => return error(Value::Null, -32600, "Invalid JSON-RPC request"),
    };
    if request.jsonrpc != "2.0"
        || !request.params.is_object()
        || request
            .id
            .as_ref()
            .is_some_and(|id| !id.is_string() && !id.is_i64() && !id.is_u64())
    {
        return error(Value::Null, -32600, "Invalid JSON-RPC request");
    }
    let Some(id) = request.id else {
        return if matches!(
            request.method.as_str(),
            "notifications/initialized" | "notifications/cancelled"
        ) {
            StatusCode::ACCEPTED.into_response()
        } else {
            StatusCode::BAD_REQUEST.into_response()
        };
    };
    let params = &request.params;
    let scoped = workspace.is_some();
    let workspace = workspace.as_deref().unwrap_or_default();
    if request.method.ends_with("/list") && params.get("cursor").is_some_and(|v| !v.is_null()) {
        return error(id, -32602, "Invalid cursor");
    }
    let result = match request.method.as_str() {
        "initialize" => {
            if params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .is_none()
                || !params.get("capabilities").is_some_and(Value::is_object)
                || params
                    .pointer("/clientInfo/name")
                    .and_then(Value::as_str)
                    .is_none()
                || params
                    .pointer("/clientInfo/version")
                    .and_then(Value::as_str)
                    .is_none()
            {
                return error(id, -32602, "Invalid initialization parameters");
            }
            let version = if params["protocolVersion"] == "2025-06-18" {
                "2025-06-18"
            } else {
                PROTOCOL_VERSION
            };
            let instructions = if scoped {
                "Workspace-scoped durable research context. Read research_guidance before writes. Tool availability follows server feature settings; refresh tools/list after settings change."
            } else {
                "Durable research context. Use beale_workspaces to choose an explicit workspace ID, then beale_tools for its enabled schemas and guidance. Use beale_read for reads and beale_call for writes. Never infer a conversation's workspace from a global UI selection. Refresh workspace tool guidance after feature settings change."
            };
            json!({"protocolVersion":version,"capabilities":{"tools":{"listChanged":false},"resources":{"subscribe":false,"listChanged":false},"prompts":{"listChanged":false}},"serverInfo":{"name":"beale-research","version":env!("CARGO_PKG_VERSION")},"instructions":instructions})
        }
        "ping" => json!({}),
        "tools/list" => match if scoped {
            server.tools(workspace)
        } else {
            Ok(crate::global::definitions())
        } {
            Ok(tools) => json!({"tools":tools}),
            Err(_) => return error(id, -32603, "Research catalog unavailable"),
        },
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return error(id, -32602, "Tool name is required");
            };
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(empty_object);
            if !arguments.is_object() {
                return error(id, -32602, "Tool arguments must be an object");
            }
            if !scoped {
                server.tool_result(server.global_call(name, arguments).await)
            } else {
                server.tool_result(server.execute(workspace, name, &arguments, host).await)
            }
        }
        "resources/list" => {
            if !scoped {
                return Json(json!({"jsonrpc":"2.0","id":id,"result":{"resources":[]}}))
                    .into_response();
            }
            json!({"resources":server.modules(workspace).unwrap_or_default().iter().map(|module| json!({"uri":module.uri,"name":format!("{} guidance",module.name),"mimeType":"text/plain"})).collect::<Vec<_>>()})
        }
        "resources/templates/list" => {
            if !scoped {
                return Json(json!({"jsonrpc":"2.0","id":id,"result":{"resourceTemplates":[]}}))
                    .into_response();
            }
            json!({"resourceTemplates":server.modules(workspace).unwrap_or_default().iter().map(|module| json!({"uriTemplate":module.template,"name":format!("{} record",module.name),"mimeType":"application/json"})).collect::<Vec<_>>()})
        }
        "resources/read" => {
            if !scoped {
                return error(id, -32002, "Research resource unavailable");
            }
            let Some(uri) = params.get("uri").and_then(Value::as_str) else {
                return error(id, -32602, "Resource URI is required");
            };
            let guidance = server
                .modules(workspace)
                .unwrap_or_default()
                .into_iter()
                .find(|module| module.uri == uri);
            let is_guidance = guidance.is_some();
            let text = if let Some(module) = guidance {
                Ok(module.guidance)
            } else {
                read_record(&server, workspace, uri)
            };
            match text {
                Ok(text) => {
                    json!({"contents":[{"uri":uri,"mimeType":if is_guidance {"text/plain"} else {"application/json"},"text":server.redact_text(&text)}]})
                }
                Err(_) => return error(id, -32002, "Research resource unavailable"),
            }
        }
        "prompts/list" => {
            if !scoped {
                return Json(json!({"jsonrpc":"2.0","id":id,"result":{"prompts":[]}}))
                    .into_response();
            }
            json!({"prompts":server.modules(workspace).unwrap_or_default().iter().map(|module| json!({"name":module.prompt,"description":format!("{} guidance",module.name)})).collect::<Vec<_>>()})
        }
        "prompts/get" => {
            if !scoped {
                return error(id, -32602, "Research prompt unavailable");
            }
            match server
                .modules(workspace)
                .unwrap_or_default()
                .into_iter()
                .find(|module| params["name"] == module.prompt)
            {
                Some(module) => {
                    let text = module.guidance;
                    json!({"messages":[{"role":"user","content":{"type":"text","text":text}}]})
                }
                None => return error(id, -32602, "Research prompt unavailable"),
            }
        }
        _ => return error(id, -32601, "Method not found"),
    };
    let response =
        json!({"jsonrpc":"2.0","id":id,"result":server.inner.redactor.redact_json(result)});
    if response.to_string().len() > MAX_RESPONSE_BYTES {
        return error(
            response["id"].clone(),
            -32603,
            "Research response exceeds the size limit; query a smaller page",
        );
    }
    Json(response).into_response()
}

fn read_record(server: &Server, workspace: &str, uri: &str) -> Result<String> {
    let _ = (server, workspace, uri);
    #[cfg(feature = "surfaces")]
    if uri.starts_with("beale://research/surfaces/") {
        return server.read_surface_resource(workspace, uri);
    }
    #[cfg(feature = "findings")]
    if uri.starts_with("beale://research/findings/") {
        return server.read_finding_resource(workspace, uri);
    }
    anyhow::bail!("resource unavailable")
}
