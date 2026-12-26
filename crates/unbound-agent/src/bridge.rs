use std::sync::mpsc::{
    Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, channel, sync_channel,
};
use std::time::Duration;

use unbound_app::AppRuntime;
use unbound_math::Vec2;

use crate::action::SemanticAction;
use crate::assert::Assertion;
use crate::pixel::PixelSource;
use crate::session::{ActionError, AgentSession};
use crate::view::TreeSnapshot;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentRequest {
    QueryTree,
    Perform(SemanticAction),
    Assert(Assertion),
    ProbeColor(Vec2),
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentReply {
    Tree(TreeSnapshot),
    Done,
    Passed,
    Failed(String),
    Color(Option<[u8; 4]>),
    Error(String),
}

impl AgentReply {
    #[must_use]
    pub fn is_failure(&self) -> bool {
        matches!(self, Self::Failed(_) | Self::Error(_))
    }
}

struct Pending {
    request: AgentRequest,
    reply: Sender<AgentReply>,
}

pub const MAX_PENDING_REQUESTS: usize = 1024;

#[derive(Clone)]
pub struct AgentBridge {
    inbox: SyncSender<Pending>,
}

pub struct AgentBridgeHandle {
    pending: Receiver<Pending>,
}

impl AgentBridge {
    #[must_use]
    pub fn new() -> (Self, AgentBridgeHandle) {
        let (inbox, pending) = sync_channel(MAX_PENDING_REQUESTS);
        (Self { inbox }, AgentBridgeHandle { pending })
    }

    pub fn request(&self, request: AgentRequest, timeout: Duration) -> AgentReply {
        let (reply, wait) = channel();
        match self.inbox.try_send(Pending { request, reply }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                return AgentReply::Error(format!(
                    "the UI thread request queue is full (limit {MAX_PENDING_REQUESTS})"
                ));
            }
            Err(TrySendError::Disconnected(_)) => {
                return AgentReply::Error(
                    "the UI thread is no longer accepting requests".to_owned(),
                );
            }
        }
        match wait.recv_timeout(timeout) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Timeout) => {
                AgentReply::Error(format!("the request timed out after {timeout:?}"))
            }
            Err(RecvTimeoutError::Disconnected) => {
                AgentReply::Error("the UI thread disconnected before replying".to_owned())
            }
        }
    }

    pub fn request_default(&self, request: AgentRequest) -> AgentReply {
        self.request(request, DEFAULT_TIMEOUT)
    }
}

impl AgentBridgeHandle {
    pub fn drain<A: unbound_app::Application>(
        &self,
        runtime: &mut AppRuntime<A>,
        mut handle: impl FnMut(&mut AgentSession<'_, A>, AgentRequest) -> AgentReply,
    ) {
        while let Ok(item) = self.pending.try_recv() {
            let Pending { request, reply } = item;
            let mut session = AgentSession::new(runtime);
            let outcome = handle(&mut session, request);
            let _ = reply.send(outcome);
        }
    }

    pub fn drain_builtin<A: unbound_app::Application>(
        &self,
        runtime: &mut AppRuntime<A>,
        mut probe: Option<&mut dyn PixelSource>,
    ) {
        self.drain(runtime, |session, request| match request {
            AgentRequest::QueryTree => AgentReply::Tree(session.view().to_tree()),
            AgentRequest::Perform(action) => match session.perform(&action) {
                Ok(()) => AgentReply::Done,
                Err(error) => AgentReply::Error(describe_action_error(&error)),
            },
            AgentRequest::Assert(assertion) => match session.assert(&assertion) {
                Ok(()) => AgentReply::Passed,
                Err(failure) => AgentReply::Failed(failure.describe()),
            },
            AgentRequest::ProbeColor(pos) => {
                let color = probe
                    .as_deref_mut()
                    .and_then(|source| source.color_at(pos))
                    .or_else(|| session.probe_color(pos));
                AgentReply::Color(color.map(to_srgb8))
            }
        });
    }
}

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

fn describe_action_error(error: &ActionError) -> String {
    error.describe()
}

#[must_use]
pub fn srgb8(color: unbound_math::Color) -> [u8; 4] {
    #[inline]
    fn quantize(v: f32) -> u8 {
        if v.is_finite() {
            (v.clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            0
        }
    }
    let [r, g, b, a] = color.to_array();
    [
        quantize(unbound_math::color::linear_to_srgb(r)),
        quantize(unbound_math::color::linear_to_srgb(g)),
        quantize(unbound_math::color::linear_to_srgb(b)),
        quantize(a),
    ]
}

fn to_srgb8(color: unbound_math::Color) -> [u8; 4] {
    srgb8(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_queue_rejects_overflow_instead_of_growing_unbounded() {
        let (bridge, _handle) = AgentBridge::new();
        for _ in 0..MAX_PENDING_REQUESTS {
            let (reply, _wait) = channel();
            bridge
                .inbox
                .try_send(Pending {
                    request: AgentRequest::QueryTree,
                    reply,
                })
                .expect("queue below limit must accept requests");
        }
        let reply = bridge.request(AgentRequest::QueryTree, Duration::from_millis(5));
        match reply {
            AgentReply::Error(msg) => assert!(msg.contains("queue is full"), "{msg}"),
            other => panic!("expected queue-full error, got {other:?}"),
        }
    }

    #[test]
    fn srgb8_clamps_non_finite_channels_to_zero() {
        let color = unbound_math::Color::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN);
        assert_eq!(srgb8(color), [0, 0, 0, 0]);
    }
}
