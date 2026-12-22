//! Provider routing, picker and state-delta handling.

use nuo_protocol::AgentResponse;

use super::{M, TranslateFacts, TranslatorState};

impl TranslatorState {
    /// Provider routing, auth/connect status, picker snapshots and the
    /// provider/context slices of state deltas.
    pub(super) fn handle_provider_state(
        &mut self,
        resp: AgentResponse,
        facts: &TranslateFacts<'_>,
    ) {
        match resp {
            AgentResponse::RouteSettings {
                provider_id,
                model,
                overrides,
            } => {
                self.emit(M::RouteSettings {
                    provider_id,
                    model,
                    overrides,
                });
            }
            AgentResponse::PermissionsCleared => {
                self.emit(M::ClearPermissions);
            }
            AgentResponse::ProviderKeys(status) => {
                self.emit(M::KeyStatus(status.into_iter().collect()));
            }
            AgentResponse::ProviderPicker(snapshot) => {
                self.emit(M::ProviderPicker(snapshot));
            }
            AgentResponse::ProviderSwitched {
                thread_id,
                provider,
                model,
                effort,
                thinking,
            } => {
                // Refreshes the hint bar for the addressed thread only
                // NOT appended to the transcript
                // (the acknowledgment is a command ack).
                let target_id = if !thread_id.is_empty() {
                    Some(thread_id)
                } else if !self.live_session.is_empty() {
                    Some(self.live_session.clone())
                } else {
                    None
                };
                if target_id.is_none() || target_id.as_deref() == Some(self.live_session.as_str()) {
                    self.current_provider = provider.clone();
                    self.current_model = model.clone();
                    self.current_effort = effort.clone();
                    self.current_thinking = thinking;
                }
                if let Some(ref tid) = target_id {
                    let ts = self.thread_mut(tid);
                    ts.provider = provider.clone();
                    ts.model = model.clone();
                    ts.effort = effort.clone();
                    ts.thinking = thinking;
                }
                self.emit(M::ProviderSwitched {
                    thread_id: target_id,
                    provider,
                    model,
                    effort,
                    thinking,
                });
            }
            AgentResponse::ProviderQuotas(snapshot) => {
                self.emit(M::ProviderQuotas(snapshot));
            }
            AgentResponse::ConnectStatus(status) => {
                match status {
                    nuo_protocol::ConnectStatus::Pending {
                        url,
                        user_code,
                        message,
                        ..
                    } => {
                        if !url.is_empty() {
                            let url_for_open = url.clone();
                            tokio::task::spawn_blocking(move || {
                                if let Err(err) = crate::shell::browser::open_browser(&url_for_open)
                                {
                                    tracing::warn!("Failed to open browser: {err}");
                                }
                            });
                        }
                        self.emit(M::Oauth(crate::shell::app::OauthAddSignal::Pending {
                            url: url.clone(),
                            user_code: user_code.clone(),
                            message: message.clone(),
                        }));
                        // The add-flow surfaces the URL/code in the
                        // OauthPending modal, so suppress the transcript
                        // notice there. Only the reconnect flow gets it.
                        let in_add_flow = facts.awaiting_oauth_add;
                        if !in_add_flow {
                            self.emit(M::NoticeDisclosure(
                                crate::shell::app::notice_catalog::ClientNotice::OauthPending {
                                    message: message.clone(),
                                    url: url.clone(),
                                    user_code: user_code.clone(),
                                }
                                .render(),
                            ));
                        }
                    }
                    nuo_protocol::ConnectStatus::Done { provider } => {
                        self.emit(M::Oauth(crate::shell::app::OauthAddSignal::Done));
                        self.emit(M::NoticeDisclosure(
                            crate::shell::app::notice_catalog::ClientNotice::OauthAuthorized {
                                provider,
                            }
                            .render(),
                        ));
                    }
                    nuo_protocol::ConnectStatus::CatalogSyncWarning {
                        provider,
                        message,
                        kind,
                    } => {
                        // A refusal is actionable and permanent (the
                        // account may not use this provider); a
                        // transient failure is not. Say which.
                        let refused = matches!(kind, nuo_protocol::CatalogSyncFailure::Refused);
                        self.emit(M::NoticeDisclosure(
                            crate::shell::app::notice_catalog::ClientNotice::CatalogSyncWarning {
                                provider,
                                message,
                                refused,
                            }
                            .render(),
                        ));
                    }
                    nuo_protocol::ConnectStatus::Failed { provider, message } => {
                        self.emit(M::Oauth(crate::shell::app::OauthAddSignal::Failed {
                            message: message.clone(),
                        }));
                        self.emit(M::NoticeDisclosure(
                            crate::shell::app::notice_catalog::ClientNotice::OauthConnectFailed {
                                provider,
                                message,
                            }
                            .render(),
                        ));
                    }
                }
            }
            AgentResponse::StateDelta(delta) => {
                if let (Some(provider), Some(model)) = (delta.provider, delta.model) {
                    let tid = delta.thread_id.clone();
                    let ts = self.thread_mut(&tid);
                    ts.provider = provider.clone();
                    ts.model = model.clone();
                    ts.effort = delta.effort.clone();
                    ts.thinking = delta.thinking;
                    self.emit(M::ProviderSwitched {
                        thread_id: Some(tid),
                        provider,
                        model,
                        effort: delta.effort,
                        thinking: delta.thinking,
                    });
                }
                if let Some(ct) = delta.context_tokens {
                    self.emit(M::ContextTokens {
                        session_id: delta.thread_id,
                        snapshot: ct,
                    });
                }
            }
            _ => {}
        }
    }
}
