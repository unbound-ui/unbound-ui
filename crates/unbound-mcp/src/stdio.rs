//! 通用 MCP `stdio` JSON-RPC 2.0 行协议桥接器。

use std::io::{BufRead, Write};

use serde_json::Value;

use crate::dispatcher::McpDispatcher;
use crate::protocol::{JsonRpcError, jsonrpc_err_response};

/// 运行通用 `stdio` JSON-RPC 2.0 桥接循环，将每行请求转发给指定传输回调。
///
/// - 空行自动跳过；
/// - 畸形 JSON 行返回标准 `-32700` 解析错误响应并继续服务后续行；
/// - 通知消息（无 `id` 或 `notifications/initialized`）转发后不向 `writer` 写出响应；
/// - 传输回调报错时若原请求携带 `id`，自动写回 `-32603` 内部错误响应，避免 MCP 客户端永久阻塞。
pub fn run_stdio_bridge<R, W, F>(mut reader: R, mut writer: W, mut forward: F) -> Result<(), String>
where
    R: BufRead,
    W: Write,
    F: FnMut(Value) -> Result<Option<Value>, String>,
{
    let mut line = String::new();
    loop {
        line.clear();
        let read_bytes = reader
            .read_line(&mut line)
            .map_err(|e| format!("stdio read failed: {e}"))?;
        if read_bytes == 0 {
            break;
        }
        let trimmed = line.trim();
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

        let req_id = req.get("id").cloned();
        let is_notification = req_id.is_none()
            || req.get("method").and_then(Value::as_str) == Some("notifications/initialized");

        match forward(req) {
            Ok(Some(resp)) if !is_notification => {
                write_json_line(&mut writer, &resp)?;
            }
            Ok(_) => {}
            Err(err) => {
                if let Some(id) = req_id.filter(|_| !is_notification) {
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
    run_stdio_bridge(reader, writer, |req| Ok(dispatcher.handle_value(req)))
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
    let serialized = serde_json::to_string(value)
        .map_err(|e| format!("failed to serialize JSON-RPC response: {e}"))?;
    writeln!(writer, "{serialized}").map_err(|e| format!("stdio write failed: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("stdio flush failed: {e}"))
}
