//! JSON-RPC 2.0 and MCP tool protocol for the streamable HTTP endpoint.
//!
//! The server speaks a single JSON-RPC message per HTTP POST on `/mcp` and
//! supports the MCP protocol version `2025-06-18` (with `2025-03-26` and
//! `2025-11-25` accepted for version negotiation). It is stateless: no
//! `Mcp-Session-Id` is assigned, notifications return HTTP 202 without a body,
//! and `GET`/`DELETE` answer `405 Method Not Allowed` because no SSE stream
//! is offered.

use serde_json::{Value, json};

use crate::config::InspectLimits;
use crate::logs::LogsRequest;
use crate::types::{
    ModifierState, Query, Screenshot, ScreenshotRequest, SetClassRequest, StateRequest, Target,
    TreeRequest, is_known_role,
};

pub(crate) use crate::{MCP_PATH, PROTOCOL_VERSION};

/// Protocol versions accepted during negotiation and in the
/// `MCP-Protocol-Version` request header.
pub(crate) const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-11-25", "2025-03-26"];

/// Server name reported in `initialize`.
pub(crate) const SERVER_NAME: &str = "rui-inspect";

/// Maximum accepted `steps` argument of the `drag` tool.
pub(crate) const MAX_DRAG_STEPS: u32 = 1000;

/// Standard JSON-RPC error codes.
pub(crate) mod codes {
    pub(crate) const PARSE_ERROR: i64 = -32700;
    pub(crate) const INVALID_REQUEST: i64 = -32600;
    pub(crate) const METHOD_NOT_FOUND: i64 = -32601;
    pub(crate) const INVALID_PARAMS: i64 = -32602;
    pub(crate) const INTERNAL_ERROR: i64 = -32603;
}

/// A JSON-RPC error suitable for an error response.
#[derive(Clone, Debug)]
pub(crate) struct JsonRpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl JsonRpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn parse_error(message: impl Into<String>) -> Self {
        Self::new(codes::PARSE_ERROR, message)
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(codes::INVALID_REQUEST, message)
    }

    pub fn method_not_found(method: &str) -> Self {
        Self::new(
            codes::METHOD_NOT_FOUND,
            format!("method not found: {method}"),
        )
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(codes::INVALID_PARAMS, message)
    }

    pub fn internal_error(message: impl Into<String>) -> Self {
        Self::new(codes::INTERNAL_ERROR, message)
    }
}

/// A parsed JSON-RPC message.
#[derive(Clone, Debug)]
pub(crate) enum JsonRpcMessage {
    Request {
        id: Value,
        method: String,
        params: Option<Value>,
    },
    Notification {
        method: String,
    },
}

/// Error from parsing a message, carrying the response id to echo.
#[derive(Clone, Debug)]
pub(crate) struct RpcFailure {
    pub id: Value,
    pub error: JsonRpcError,
}

/// Parses a HTTP body as one JSON-RPC request or notification.
pub(crate) fn parse_message(body: &[u8]) -> Result<JsonRpcMessage, RpcFailure> {
    let value: Value = serde_json::from_slice(body).map_err(|error| RpcFailure {
        id: Value::Null,
        error: JsonRpcError::parse_error(format!("invalid JSON: {error}")),
    })?;
    let object = match value.as_object() {
        Some(object) => object,
        None => {
            return Err(RpcFailure {
                id: Value::Null,
                error: JsonRpcError::invalid_request("JSON-RPC message must be an object"),
            });
        }
    };

    let has_id = object.contains_key("id");
    let id = object.get("id");
    let response_id = match id {
        Some(Value::String(_)) | Some(Value::Number(_)) | Some(Value::Null) => {
            id.cloned().unwrap_or(Value::Null)
        }
        None => Value::Null,
        Some(_) => {
            return Err(RpcFailure {
                id: Value::Null,
                error: JsonRpcError::invalid_request("id must be a string, number, or null"),
            });
        }
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(RpcFailure {
            id: response_id,
            error: JsonRpcError::invalid_request("jsonrpc must be \"2.0\""),
        });
    }
    let method = match object.get("method").and_then(Value::as_str) {
        Some(method) if !method.is_empty() => method.to_string(),
        _ => {
            return Err(RpcFailure {
                id: response_id,
                error: JsonRpcError::invalid_request("method must be a non-empty string"),
            });
        }
    };
    let params = match object.get("params") {
        None | Some(Value::Null) => None,
        Some(value @ Value::Object(_)) | Some(value @ Value::Array(_)) => Some(value.clone()),
        Some(_) => {
            return Err(RpcFailure {
                id: response_id,
                error: JsonRpcError::invalid_request("params must be an object or array"),
            });
        }
    };
    if has_id {
        Ok(JsonRpcMessage::Request {
            id: response_id,
            method,
            params,
        })
    } else {
        Ok(JsonRpcMessage::Notification { method })
    }
}

/// Builds the result object of an `initialize` request.
pub(crate) fn initialize_result(params: Option<&Value>) -> Result<Value, JsonRpcError> {
    let params = match params {
        Some(Value::Object(object)) => Some(object),
        Some(_) => {
            return Err(JsonRpcError::invalid_params(
                "initialize params must be an object",
            ));
        }
        None => None,
    };
    let requested = params
        .and_then(|object| object.get("protocolVersion"))
        .and_then(Value::as_str)
        .unwrap_or(PROTOCOL_VERSION);
    if let Some(object) = params
        && object.contains_key("protocolVersion")
        && object
            .get("protocolVersion")
            .and_then(Value::as_str)
            .is_none()
    {
        return Err(JsonRpcError::invalid_params(
            "protocolVersion must be a string",
        ));
    }
    let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
        requested
    } else {
        PROTOCOL_VERSION
    };
    Ok(json!({
        "protocolVersion": negotiated,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") }
    }))
}

/// Returns the `tools/list` result with JSON schemas for every tool.
pub(crate) fn tools_list_result(limits: &InspectLimits) -> Value {
    json!({
        "tools": [
            {
                "name": "tree",
                "description": "Return the semantic element tree with roles, names, state, classes, computed layout and source locations.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "max_depth": { "type": "integer", "minimum": 0 }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "query",
                "description": "Find visible elements by accessibility role, name, text or test_id.",
                "inputSchema": query_schema()
            },
            {
                "name": "click",
                "description": "Click the center of a queried element or an absolute point through the normal event pipeline.",
                "inputSchema": {
                    "type": "object",
                    "properties": { "target": target_schema() },
                    "required": ["target"],
                    "additionalProperties": false
                }
            },
            {
                "name": "type",
                "description": "Type text as a sequence of character key events into the focused element.",
                "inputSchema": {
                    "type": "object",
                    "properties": { "text": { "type": "string" } },
                    "required": ["text"],
                    "additionalProperties": false
                }
            },
            {
                "name": "key",
                "description": "Press and release one key by name, optionally with modifier keys held.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "key": { "type": "string" },
                        "modifiers": modifier_schema()
                    },
                    "required": ["key"],
                    "additionalProperties": false
                }
            },
            {
                "name": "scroll",
                "description": "Scroll at a queried element or point by a logical-pixel delta.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "target": target_schema(),
                        "dx": { "type": "number" },
                        "dy": { "type": "number" }
                    },
                    "required": ["target", "dx", "dy"],
                    "additionalProperties": false
                }
            },
            {
                "name": "drag",
                "description": "Press at one target, move in steps and release at another target.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "from": target_schema(),
                        "to": target_schema(),
                        "steps": {
                            "type": "integer",
                            "minimum": 0,
                            "maximum": MAX_DRAG_STEPS,
                            "default": 4
                        }
                    },
                    "required": ["from", "to"],
                    "additionalProperties": false
                }
            },
            {
                "name": "screenshot",
                "description": "Capture the window or one queried element as a PNG image.",
                "inputSchema": {
                    "type": "object",
                    "properties": { "element": query_schema() },
                    "additionalProperties": false
                }
            },
            {
                "name": "state",
                "description": "Read reactive signal values of a component, optionally filtered by path.",
                "inputSchema": {
                    "type": "object",
                    "properties": { "path": { "type": "string" } },
                    "additionalProperties": false
                }
            },
            {
                "name": "set_class",
                "description": "Replace the utility classes of one queried element and return a screenshot of the result.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "target": query_schema(),
                        "class": { "type": "string" }
                    },
                    "required": ["target", "class"],
                    "additionalProperties": false
                }
            },
            {
                "name": "wait_for",
                "description": "Wait until a query matches exactly one element or the timeout in milliseconds expires. Values above the schema maximum are rejected.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "query": query_schema(),
                        "timeout_ms": {
                            "type": "integer",
                            "minimum": 0,
                            "maximum": limits.max_wait_timeout_ms,
                            "description": format!(
                                "Maximum wait in milliseconds; values above {} are rejected.",
                                limits.max_wait_timeout_ms
                            )
                        }
                    },
                    "required": ["query", "timeout_ms"],
                    "additionalProperties": false
                }
            },
            {
                "name": "logs",
                "description": "Read panics, style parser warnings and accessibility warnings from a bounded ring buffer.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "cursor": { "type": "integer", "minimum": 0 },
                        "limit": { "type": "integer", "minimum": 0 }
                    },
                    "additionalProperties": false
                }
            }
        ]
    })
}

fn query_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "role": { "type": "string", "enum": crate::types::ROLE_NAMES },
            "name": { "type": "string" },
            "text": { "type": "string" },
            "test_id": { "type": "string" }
        },
        "additionalProperties": false
    })
}

fn target_schema() -> Value {
    json!({
        "oneOf": [
            {
                "type": "object",
                "properties": {
                    "kind": { "const": "query" },
                    "query": query_schema()
                },
                "required": ["kind", "query"],
                "additionalProperties": false
            },
            {
                "type": "object",
                "properties": {
                    "kind": { "const": "point" },
                    "x": { "type": "number" },
                    "y": { "type": "number" }
                },
                "required": ["kind", "x", "y"],
                "additionalProperties": false
            }
        ]
    })
}

fn modifier_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "shift": { "type": "boolean" },
            "control": { "type": "boolean" },
            "alt": { "type": "boolean" },
            "meta": { "type": "boolean" },
            "caps_lock": { "type": "boolean" }
        },
        "additionalProperties": false
    })
}

/// Typed tool call decoded from `tools/call` arguments.
#[derive(Clone, Debug)]
pub(crate) enum ToolCall {
    Tree(TreeRequest),
    Query(Query),
    Click(Target),
    Type {
        text: String,
    },
    Key {
        key: String,
        modifiers: ModifierState,
    },
    Scroll {
        target: Target,
        dx: f32,
        dy: f32,
    },
    Drag {
        from: Target,
        to: Target,
        steps: u32,
    },
    Screenshot(ScreenshotRequest),
    State(StateRequest),
    SetClass(SetClassRequest),
    WaitFor {
        query: Query,
        timeout_ms: u64,
    },
    Logs(LogsRequest),
}

/// Decodes the `params` object of a `tools/call` request.
pub(crate) fn parse_tool_call(
    params: Option<&Value>,
    limits: &InspectLimits,
) -> Result<ToolCall, JsonRpcError> {
    let params = match params {
        Some(Value::Object(object)) => object,
        Some(_) => {
            return Err(JsonRpcError::invalid_params(
                "tools/call params must be an object",
            ));
        }
        None => {
            return Err(JsonRpcError::invalid_params(
                "tools/call params are required",
            ));
        }
    };
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| JsonRpcError::invalid_params("tools/call params.name must be a string"))?;
    let arguments = match params.get("arguments") {
        None | Some(Value::Null) => Value::Object(serde_json::Map::new()),
        Some(Value::Object(object)) => Value::Object(object.clone()),
        Some(_) => {
            return Err(JsonRpcError::invalid_params(
                "tools/call params.arguments must be an object",
            ));
        }
    };
    match name {
        "tree" => {
            let request: TreeRequest = decode(&arguments, "tree")?;
            Ok(ToolCall::Tree(request))
        }
        "query" => {
            let query: Query = decode(&arguments, "query")?;
            validate_query(&query)?;
            Ok(ToolCall::Query(query))
        }
        "click" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                target: Target,
            }
            let args: Args = decode(&arguments, "click")?;
            validate_target(&args.target)?;
            Ok(ToolCall::Click(args.target))
        }
        "type" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                text: String,
            }
            let args: Args = decode(&arguments, "type")?;
            Ok(ToolCall::Type { text: args.text })
        }
        "key" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                key: String,
                #[serde(default)]
                modifiers: ModifierState,
            }
            let args: Args = decode(&arguments, "key")?;
            Ok(ToolCall::Key {
                key: args.key,
                modifiers: args.modifiers,
            })
        }
        "scroll" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                target: Target,
                dx: f32,
                dy: f32,
            }
            let args: Args = decode(&arguments, "scroll")?;
            validate_target(&args.target)?;
            Ok(ToolCall::Scroll {
                target: args.target,
                dx: args.dx,
                dy: args.dy,
            })
        }
        "drag" => {
            fn default_steps() -> u32 {
                4
            }
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                from: Target,
                to: Target,
                #[serde(default = "default_steps")]
                steps: u32,
            }
            let args: Args = decode(&arguments, "drag")?;
            validate_target(&args.from)?;
            validate_target(&args.to)?;
            if args.steps > MAX_DRAG_STEPS {
                return Err(JsonRpcError::invalid_params(format!(
                    "drag steps {} exceeds maximum {MAX_DRAG_STEPS}",
                    args.steps
                )));
            }
            Ok(ToolCall::Drag {
                from: args.from,
                to: args.to,
                steps: args.steps,
            })
        }
        "screenshot" => {
            let request: ScreenshotRequest = decode(&arguments, "screenshot")?;
            if let Some(query) = &request.element {
                validate_query(query)?;
            }
            Ok(ToolCall::Screenshot(request))
        }
        "state" => {
            let request: StateRequest = decode(&arguments, "state")?;
            Ok(ToolCall::State(request))
        }
        "set_class" => {
            let request: SetClassRequest = decode(&arguments, "set_class")?;
            validate_query(&request.target)?;
            Ok(ToolCall::SetClass(request))
        }
        "wait_for" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                query: Query,
                timeout_ms: u64,
            }
            let args: Args = decode(&arguments, "wait_for")?;
            validate_query(&args.query)?;
            if args.timeout_ms > limits.max_wait_timeout_ms {
                return Err(JsonRpcError::invalid_params(format!(
                    "wait_for timeout_ms {} exceeds maximum {} ms",
                    args.timeout_ms, limits.max_wait_timeout_ms
                )));
            }
            Ok(ToolCall::WaitFor {
                query: args.query,
                timeout_ms: args.timeout_ms,
            })
        }
        "logs" => {
            let request: LogsRequest = decode(&arguments, "logs")?;
            Ok(ToolCall::Logs(request))
        }
        other => Err(JsonRpcError::invalid_params(format!(
            "unknown tool: {other}"
        ))),
    }
}

fn decode<T: serde::de::DeserializeOwned>(
    arguments: &Value,
    tool: &str,
) -> Result<T, JsonRpcError> {
    serde_json::from_value(arguments.clone())
        .map_err(|error| JsonRpcError::invalid_params(format!("invalid {tool} arguments: {error}")))
}

fn validate_query(query: &Query) -> Result<(), JsonRpcError> {
    if let Some(role) = &query.role
        && !is_known_role(role)
    {
        return Err(JsonRpcError::invalid_params(format!(
            "unknown accessibility role: {role}"
        )));
    }
    Ok(())
}

fn validate_target(target: &Target) -> Result<(), JsonRpcError> {
    match target {
        Target::Query { query } => validate_query(query),
        Target::Point { x, y } => {
            if !x.is_finite() || !y.is_finite() {
                return Err(JsonRpcError::invalid_params(
                    "target point coordinates must be finite",
                ));
            }
            Ok(())
        }
    }
}

/// Builds a JSON-RPC result response.
pub(crate) fn response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// Builds a JSON-RPC error response.
pub(crate) fn error_response(id: Value, error: &JsonRpcError) -> Value {
    let mut error_value = json!({
        "code": error.code,
        "message": error.message,
    });
    if let Some(data) = &error.data {
        error_value
            .as_object_mut()
            .expect("error object")
            .insert(String::from("data"), data.clone());
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error_value })
}

/// Builds a text content block for `tools/call`.
pub(crate) fn text_content(text: impl Into<String>) -> Value {
    json!({ "type": "text", "text": text.into() })
}

/// Builds a PNG image content block for `tools/call`.
pub(crate) fn image_content(screenshot: &Screenshot) -> Value {
    json!({
        "type": "image",
        "data": crate::util::base64_encode(&screenshot.png),
        "mimeType": "image/png"
    })
}

/// Builds the `tools/call` result wrapper.
pub(crate) fn tool_result(content: Vec<Value>, is_error: bool) -> Value {
    json!({ "content": content, "isError": is_error })
}

/// Builds an error text content block from a backend failure.
pub(crate) fn error_content(code: &str, message: &str) -> Value {
    text_content(json!({ "code": code, "message": message }).to_string())
}
