use super::attach::{dial_local_wire, finish_handshake_with_options, finish_server_hello};
use super::*;
pub use nuo_host::websocket::RemoteServer;
#[derive(Debug, Clone)]
pub enum ClientTarget {
    Local(Discovery),
    Remote(RemoteServer),
}

impl ClientTarget {
    async fn dial(&self) -> Result<(BoxWireSink, BoxWireStream), AttachError> {
        tokio::time::timeout(Duration::from_secs(10), async {
            match self {
                Self::Local(info) => dial_local_wire(info).await,
                Self::Remote(remote) => connect_ws_wire(
                    &remote.url(),
                    Some(&remote.token),
                    netune::WsSessionConfig::default(),
                )
                .await
                .map_err(AttachError::transport),
            }
        })
        .await
        .map_err(|_| AttachError::transport("server connection timed out"))?
    }
    pub async fn connect_server(&self, monitor: Option<MonitorAction>) -> ServerLinkResult {
        finish_server_hello(self.dial().await?, monitor).await
    }
    pub async fn connect(
        &self,
        target: ThreadTarget,
        project: Option<PathBuf>,
        posture: HumanChannelPosture,
    ) -> AttachResult {
        let project = match self {
            Self::Local(_) => project.or_else(|| std::env::current_dir().ok()),
            Self::Remote(_) => None,
        };
        finish_handshake_with_options(self.dial().await?, target, project, None, posture).await
    }
    pub fn endpoint_display(&self) -> String {
        match self {
            Self::Local(info) => {
                if info.port > 0 {
                    format!("127.0.0.1:{}", info.port)
                } else {
                    "local UDS".to_string()
                }
            }
            Self::Remote(remote) => remote.endpoint_display(),
        }
    }
}

pub fn parse_remote(addr: &str, token: Option<String>) -> Result<RemoteServer, String> {
    RemoteServer::parse(
        addr,
        token
            .filter(|s| !s.trim().is_empty())
            .or_else(|| std::env::var("NUO_TOKEN").ok()),
    )
}
