use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use nnshaperd::protocol::{DaemonSnapshot, Request, Response};

pub const DEFAULT_SOCKET_PATH: &str = "/var/run/nnshaper.sock";
const IO_TIMEOUT: Duration = Duration::from_secs(5);

pub struct IpcClient {
    socket_path: String,
    stream: UnixStream,
}

impl IpcClient {
    pub fn connect(socket_path: &str) -> Result<Self, String> {
        let stream = UnixStream::connect(socket_path).map_err(|err| match err.kind() {
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => format!(
                "Cannot connect to nnshaperd at '{socket_path}': daemon is not running.\n\
                 Install and start it from nnShaper Settings, or run 'sudo make install-daemon'."
            ),
            ErrorKind::PermissionDenied => format!(
                "Permission denied connecting to '{socket_path}'.\n\
                 Ensure your user belongs to the 'staff' group and check socket permissions."
            ),
            _ => format!("Failed to connect to nnshaperd at '{socket_path}': {err}"),
        })?;
        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
        Ok(Self {
            socket_path: socket_path.to_string(),
            stream,
        })
    }

    pub fn send(&mut self, req: &Request) -> Result<Response, String> {
        let mut payload =
            serde_json::to_string(req).map_err(|e| format!("Failed to serialize request: {e}"))?;
        payload.push('\n');

        self.stream
            .write_all(payload.as_bytes())
            .and_then(|_| self.stream.flush())
            .map_err(|e| {
                format!(
                    "Failed to send request to nnshaperd ({}): {e}",
                    self.socket_path
                )
            })?;

        let reader_stream = self
            .stream
            .try_clone()
            .map_err(|e| format!("Failed to clone IPC stream: {e}"))?;
        let mut reader = BufReader::new(reader_stream);
        let mut line = String::new();
        let n = reader.read_line(&mut line).map_err(|e| {
            format!(
                "Failed to read response from nnshaperd ({}): {e}",
                self.socket_path
            )
        })?;
        if n == 0 {
            return Err(format!(
                "nnshaperd ({}) closed the connection unexpectedly.",
                self.socket_path
            ));
        }

        let resp: Response = serde_json::from_str(line.trim())
            .map_err(|e| format!("Invalid response from nnshaperd: {e}"))?;
        if !resp.ok {
            let msg = resp
                .error
                .unwrap_or_else(|| "unknown daemon error".to_string());
            return Err(format!("Daemon error: {msg}"));
        }
        Ok(resp)
    }

    pub fn ping(&mut self) -> Result<Response, String> {
        self.send(&Request::Ping)
    }

    pub fn get_snapshot(&mut self) -> Result<DaemonSnapshot, String> {
        let resp = self.send(&Request::GetSnapshot)?;
        resp.snapshot
            .ok_or_else(|| "Daemon returned empty snapshot.".to_string())
    }

    pub fn set_rule(
        &mut self,
        app_id: String,
        download_limit_bps: Option<u64>,
        upload_limit_bps: Option<u64>,
        blocked: bool,
    ) -> Result<(), String> {
        self.send(&Request::SetRule {
            app_id,
            download_limit_bps,
            upload_limit_bps,
            blocked,
        })?;
        Ok(())
    }

    pub fn set_global_rule(
        &mut self,
        download_limit_bps: Option<u64>,
        upload_limit_bps: Option<u64>,
    ) -> Result<(), String> {
        self.send(&Request::SetGlobalRule {
            download_limit_bps,
            upload_limit_bps,
        })?;
        Ok(())
    }

    pub fn reset_all(&mut self) -> Result<(), String> {
        self.send(&Request::ResetAll)?;
        Ok(())
    }

    pub fn set_enabled(&mut self, enabled: bool) -> Result<(), String> {
        self.send(&Request::SetEnabled { enabled })?;
        Ok(())
    }
}
