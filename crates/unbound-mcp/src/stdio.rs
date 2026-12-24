//! 通用 MCP `stdio` JSON-RPC 2.0 行协议桥接器。

use std::io::{BufRead, Write};

use serde_json::Value;

use crate::dispatcher::McpDispatcher;
use crate::http::DEFAULT_MAX_BODY_BYTES;
use crate::protocol::{JsonRpcError, jsonrpc_err_response};

/// `stdio` JSON-RPC 单行消息默认最大字节上限（16 MiB），防范超长畸形输入引发 OOM。
pub const DEFAULT_MAX_STDIO_LINE_BYTES: usize = DEFAULT_MAX_BODY_BYTES;

/// 单行读入缓冲在超大消息后自动收缩的保留阈值（64 KiB），避免峰值内存常驻。
const STDIO_LINE_SHRINK_THRESHOLD: usize = 64 * 1024;

enum BoundedLineRead {
    Eof,
    Line,
    TooLong,
}

fn read_bounded_stdio_line<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> Result<BoundedLineRead, String> {
    buf.clear();
    if buf.capacity() > STDIO_LINE_SHRINK_THRESHOLD {
        buf.shrink_to(STDIO_LINE_SHRINK_THRESHOLD);
    }

    let mut oversized = false;
    loop {
        let available = reader
            .fill_buf()
            .map_err(|e| format!("stdio read failed: {e}"))?;
        if available.is_empty() {
            if oversized {
                return Ok(BoundedLineRead::TooLong);
            }
            return Ok(if buf.is_empty() {
                BoundedLineRead::Eof
            } else {
                BoundedLineRead::Line
            });
        }

        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take_len = pos + 1;
            if !oversized {
                if buf.len().saturating_add(take_len) > max_bytes {
                    oversized = true;
                    buf.clear();
                } else {
                    buf.extend_from_slice(&available[..take_len]);
                }
            }
            reader.consume(take_len);
            return Ok(if oversized {
                BoundedLineRead::TooLong
            } else {
                BoundedLineRead::Line
            });
        }

        let avail_len = available.len();
        if !oversized {
            if buf.len().saturating_add(avail_len) > max_bytes {
                oversized = true;
                buf.clear();
            } else {
                buf.extend_from_slice(available);
            }
        }
        reader.consume(avail_len);
    }
}

/// 运行通用 `stdio` JSON-RPC 2.0 桥接循环，将每行请求转发给指定传输回调。
///
/// - 空行自动跳过；
/// - 超过 [`DEFAULT_MAX_STDIO_LINE_BYTES`] 的超长行会被安全丢弃并返回 `-32600` 错误，避免 OOM；
/// - 畸形 JSON 行返回标准 `-32700` 解析错误响应并继续服务后续行；
/// - 通知消息（无 `id` 或 `notifications/initialized`）转发后不向 `writer` 写出响应；
/// - 传输回调报错时若原请求携带 `id`，自动写回 `-32603` 内部错误响应，避免 MCP 客户端永久阻塞。
pub fn run_stdio_bridge<R, W, F>(reader: R, writer: W, forward: F) -> Result<(), String>
where
    R: BufRead,
    W: Write,
    F: FnMut(Value) -> Result<Option<Value>, String>,
{
    run_stdio_bridge_with_max_bytes(reader, writer, DEFAULT_MAX_STDIO_LINE_BYTES, forward)
}

/// 以自定义单行最大字节上限运行通用 `stdio` JSON-RPC 2.0 桥接循环。
pub fn run_stdio_bridge_with_max_bytes<R, W, F>(
    mut reader: R,
    mut writer: W,
    max_line_bytes: usize,
    mut forward: F,
) -> Result<(), String>
where
    R: BufRead,
    W: Write,
    F: FnMut(Value) -> Result<Option<Value>, String>,
{
    let mut line_buf = Vec::new();
    loop {
        match read_bounded_stdio_line(&mut reader, &mut line_buf, max_line_bytes)? {
            BoundedLineRead::Eof => break,
            BoundedLineRead::TooLong => {
                let err_resp = jsonrpc_err_response(
                    Value::Null,
                    &JsonRpcError::invalid_request("JSON-RPC line exceeds maximum allowed size"),
                );
                write_json_line(&mut writer, &err_resp)?;
                continue;
            }
            BoundedLineRead::Line => {}
        }

        let Ok(line_str) = std::str::from_utf8(&line_buf) else {
            let err_resp = jsonrpc_err_response(
                Value::Null,
                &JsonRpcError::parse_error("invalid UTF-8 in JSON-RPC line"),
            );
            write_json_line(&mut writer, &err_resp)?;
            continue;
        };

        let trimmed = line_str.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let err_resp = jsonrpc_err_response(
                    Value::Null,
                    &JsonRpcError::parse_error(format!("invalid JSON-RPC line: {err}")),
                );
                write_json_line(&mut writer, &err_resp)?;
                continue;
            }
        };

        let is_notification = req.get("id").is_none()
            || req.get("method").and_then(Value::as_str) == Some("notifications/initialized");
        let req_id = if is_notification {
            None
        } else {
            req.get("id").cloned()
        };

        match forward(req) {
            Ok(Some(resp)) if !is_notification => {
                write_json_line(&mut writer, &resp)?;
            }
            Ok(_) => {}
            Err(err) => {
                if let Some(id) = req_id {
                    let err_resp = jsonrpc_err_response(id, &JsonRpcError::internal_error(err));
                    write_json_line(&mut writer, &err_resp)?;
                }
            }
        }
    }
    Ok(())
}

/// 将 `stdio` 读写流直接连接到内存中的 [`McpDispatcher`]（适合纯后端或独立进程直接提供 stdio MCP）。
pub fn run_stdio_with_dispatcher<R, W>(
    reader: R,
    writer: W,
    dispatcher: &McpDispatcher,
) -> Result<(), String>
where
    R: BufRead,
    W: Write,
{
    run_stdio_bridge_with_max_bytes(reader, writer, dispatcher.max_body_bytes(), |req| {
        Ok(dispatcher.handle_value(req))
    })
}

/// 绑定当前进程的 `stdin` / `stdout` 运行通用 MCP 桥接循环。
pub fn run_process_stdio_bridge<F>(forward: F) -> Result<(), String>
where
    F: FnMut(Value) -> Result<Option<Value>, String>,
{
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    run_stdio_bridge(stdin.lock(), stdout.lock(), forward)
}

fn write_json_line<W: Write>(writer: &mut W, value: &Value) -> Result<(), String> {
    serde_json::to_writer(&mut *writer, value)
        .map_err(|e| format!("failed to serialize JSON-RPC response: {e}"))?;
    writer
        .write_all(b"\n")
        .map_err(|e| format!("stdio write failed: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("stdio flush failed: {e}"))
}
