//! Multi-User Collaboration panel for the Cairn editor.
//!
//! Styled after the editor's Graphite Dark theme and Unreal's Multi-User
//! Editing browser. Provides Host/Join controls, a green/muted connection
//! status pill, a live sync sequence counter, and active peer cards.

// Graphite Dark palette matching `cairn-editor/src/main.rs`.
const C_BG_INPUT: egui::Color32 = egui::Color32::from_rgb(19, 22, 29);
const C_BG_WIDGET: egui::Color32 = egui::Color32::from_rgb(39, 45, 57);
const C_CARD_BG: egui::Color32 = egui::Color32::from_rgb(33, 38, 48);
const C_BORDER: egui::Color32 = egui::Color32::from_rgb(41, 47, 59);
const C_SUB_BORDER: egui::Color32 = egui::Color32::from_rgb(56, 64, 80);
const C_BLUE: egui::Color32 = egui::Color32::from_rgb(36, 98, 168);
const C_BLUE_BRIGHT: egui::Color32 = egui::Color32::from_rgb(76, 158, 245);
const C_TEXT: egui::Color32 = egui::Color32::from_rgb(226, 232, 240);
const C_MUTED: egui::Color32 = egui::Color32::from_rgb(138, 148, 166);
const C_GREEN_OK: egui::Color32 = egui::Color32::from_rgb(52, 211, 153);
const C_GREEN_BG: egui::Color32 = egui::Color32::from_rgb(20, 48, 41);
const C_GREEN_BORDER: egui::Color32 = egui::Color32::from_rgb(42, 112, 87);
const C_AMBER: egui::Color32 = egui::Color32::from_rgb(245, 184, 76);
const C_DANGER_BG: egui::Color32 = egui::Color32::from_rgb(68, 30, 34);
const C_DANGER_BORDER: egui::Color32 = egui::Color32::from_rgb(122, 48, 56);
const C_DANGER_TEXT: egui::Color32 = egui::Color32::from_rgb(248, 165, 165);

/// User-triggered session transition emitted by [`show_collab_panel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollabAction {
    Host,
    Join,
    Disconnect,
}

/// A single participant shown in the active peer list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabPeer {
    pub id: String,
    pub display_name: String,
    pub is_host: bool,
    pub latency_ms: Option<u32>,
    pub accent_color: [u8; 3],
    pub active_selection: Option<String>,
}

impl CollabPeer {
    pub fn new(id: impl Into<String>, display_name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            display_name: display_name.into(),
            is_host: false,
            latency_ms: None,
            accent_color: [76, 158, 245],
            active_selection: None,
        }
    }

    pub fn with_host(mut self, is_host: bool) -> Self {
        self.is_host = is_host;
        self
    }

    pub fn with_latency_ms(mut self, latency_ms: u32) -> Self {
        self.latency_ms = Some(latency_ms);
        self
    }

    pub fn with_accent_color(mut self, rgb: [u8; 3]) -> Self {
        self.accent_color = rgb;
        self
    }

    pub fn with_active_selection(mut self, selection: impl Into<String>) -> Self {
        self.active_selection = Some(selection.into());
        self
    }
}

/// UI state for the Multi-User / Collab panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabUiState {
    pub host_address: String,
    pub display_name: String,
    pub connected: bool,
    pub peers: Vec<CollabPeer>,
    pub sync_seq: u64,
    pub is_hosting: bool,
    pub pending_action: Option<CollabAction>,
}

impl Default for CollabUiState {
    fn default() -> Self {
        Self {
            host_address: "127.0.0.1:7878".to_owned(),
            display_name: "Developer".to_owned(),
            connected: false,
            peers: Vec::new(),
            sync_seq: 0,
            is_hosting: false,
            pending_action: None,
        }
    }
}

impl CollabUiState {
    /// Returns true if the current inputs are valid to host or join a session.
    pub fn can_connect(&self) -> bool {
        !self.host_address.trim().is_empty() && !self.display_name.trim().is_empty()
    }

    /// Consumes and returns the latest button action requested by the user.
    pub fn take_action(&mut self) -> Option<CollabAction> {
        self.pending_action.take()
    }

    /// Transitions state to a connected host or client session.
    pub fn mark_connected(&mut self, hosting: bool) {
        self.connected = true;
        self.is_hosting = hosting;
    }

    /// Transitions state back to offline and clears remote peers.
    pub fn mark_disconnected(&mut self) {
        self.connected = false;
        self.is_hosting = false;
        self.peers.clear();
    }
}

/// Renders the Multi-User / Collab panel inside the given `egui::Ui`.
pub fn show_collab_panel(ui: &mut egui::Ui, state: &mut CollabUiState) {
    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);

    // Header row: panel title + green/muted connection status pill.
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Multi-User Session")
                .size(13.0)
                .strong()
                .color(C_TEXT),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            draw_status_pill(ui, state.connected, state.is_hosting);
        });
    });

    // Session controls card.
    egui::Frame::new()
        .fill(C_CARD_BG)
        .stroke(egui::Stroke::new(1.0, C_BORDER))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            egui::Grid::new("collab_session_inputs")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("Name").size(11.5).color(C_MUTED));
                    ui.add_enabled(
                        !state.connected,
                        egui::TextEdit::singleline(&mut state.display_name)
                            .hint_text("Display name")
                            .desired_width(f32::INFINITY)
                            .background_color(C_BG_INPUT),
                    );
                    ui.end_row();

                    ui.label(egui::RichText::new("Host").size(11.5).color(C_MUTED));
                    ui.add_enabled(
                        !state.connected,
                        egui::TextEdit::singleline(&mut state.host_address)
                            .hint_text("127.0.0.1:7878")
                            .desired_width(f32::INFINITY)
                            .background_color(C_BG_INPUT),
                    );
                    ui.end_row();
                });

            ui.add_space(6.0);

            let can_connect = state.can_connect();
            let full_w = ui.available_width();
            if !state.connected {
                let half_w = ((full_w - 6.0) * 0.5).max(60.0);
                ui.add_enabled_ui(can_connect, |ui| {
                    ui.horizontal(|ui| {
                        let host_btn = egui::Button::new(
                            egui::RichText::new("Host")
                                .size(12.0)
                                .strong()
                                .color(C_TEXT),
                        )
                        .fill(C_BLUE)
                        .stroke(egui::Stroke::new(1.0, C_BLUE_BRIGHT))
                        .corner_radius(egui::CornerRadius::same(3));

                        if ui
                            .add_sized([half_w, 24.0], host_btn)
                            .on_hover_text("Start hosting a collaborative session")
                            .clicked()
                        {
                            state.mark_connected(true);
                            state.pending_action = Some(CollabAction::Host);
                        }

                        let join_btn = egui::Button::new(
                            egui::RichText::new("Join")
                                .size(12.0)
                                .strong()
                                .color(C_TEXT),
                        )
                        .fill(C_BG_WIDGET)
                        .stroke(egui::Stroke::new(1.0, C_SUB_BORDER))
                        .corner_radius(egui::CornerRadius::same(3));

                        if ui
                            .add_sized([half_w, 24.0], join_btn)
                            .on_hover_text("Join an existing session at the host address")
                            .clicked()
                        {
                            state.mark_connected(false);
                            state.pending_action = Some(CollabAction::Join);
                        }
                    });
                });
            } else {
                let disconnect_btn = egui::Button::new(
                    egui::RichText::new("Disconnect")
                        .size(12.0)
                        .strong()
                        .color(C_DANGER_TEXT),
                )
                .fill(C_DANGER_BG)
                .stroke(egui::Stroke::new(1.0, C_DANGER_BORDER))
                .corner_radius(egui::CornerRadius::same(3));

                if ui
                    .add_sized([full_w, 24.0], disconnect_btn)
                    .on_hover_text("Leave the active multi-user session")
                    .clicked()
                {
                    state.mark_disconnected();
                    state.pending_action = Some(CollabAction::Disconnect);
                }
            }
        });

    // Sync sequence counter strip.
    egui::Frame::new()
        .fill(C_BG_INPUT)
        .stroke(egui::Stroke::new(1.0, C_BORDER))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("SYNC SEQ")
                        .size(10.5)
                        .strong()
                        .color(C_MUTED),
                );
                ui.label(
                    egui::RichText::new(format_sync_seq(state.sync_seq))
                        .size(12.0)
                        .monospace()
                        .strong()
                        .color(if state.connected {
                            C_BLUE_BRIGHT
                        } else {
                            C_MUTED
                        }),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let peer_count = state.peers.len();
                    let label = if peer_count == 1 {
                        "1 peer".to_owned()
                    } else {
                        format!("{peer_count} peers")
                    };
                    ui.label(egui::RichText::new(label).size(11.0).color(C_MUTED));
                });
            });
        });

    // Active peer cards.
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(format!("ACTIVE PEERS ({})", state.peers.len()))
            .size(10.5)
            .strong()
            .color(C_MUTED),
    );

    if state.peers.is_empty() {
        egui::Frame::new()
            .fill(C_CARD_BG)
            .stroke(egui::Stroke::new(1.0, C_BORDER))
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let empty_msg = if state.connected {
                    "Waiting for peers to join..."
                } else {
                    "Host or join a session to collaborate."
                };
                ui.centered_and_justified(|ui| {
                    ui.label(egui::RichText::new(empty_msg).size(11.5).color(C_MUTED));
                });
            });
    } else {
        egui::ScrollArea::vertical()
            .id_salt("collab_peers_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for peer in &state.peers {
                    draw_peer_card(ui, peer);
                    ui.add_space(4.0);
                }
            });
    }
}

fn draw_status_pill(ui: &mut egui::Ui, connected: bool, is_hosting: bool) {
    let (label, fg, bg, border) = status_pill_style(connected, is_hosting);
    egui::Frame::new()
        .fill(bg)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) =
                    ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.2, fg);
                ui.label(egui::RichText::new(label).size(10.0).strong().color(fg));
            });
        });
}

fn draw_peer_card(ui: &mut egui::Ui, peer: &CollabPeer) {
    let accent = egui::Color32::from_rgb(
        peer.accent_color[0],
        peer.accent_color[1],
        peer.accent_color[2],
    );

    egui::Frame::new()
        .fill(C_CARD_BG)
        .stroke(egui::Stroke::new(1.0, C_BORDER))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // Avatar circle with initials.
                let avatar_size = egui::vec2(26.0, 26.0);
                let (rect, _) = ui.allocate_exact_size(avatar_size, egui::Sense::hover());
                let painter = ui.painter();
                painter.circle_filled(rect.center(), 13.0, accent.gamma_multiply(0.28));
                painter.circle_stroke(rect.center(), 13.0, egui::Stroke::new(1.0, accent));
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    peer_initials(&peer.display_name),
                    egui::FontId::proportional(10.5),
                    C_TEXT,
                );

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(&peer.display_name)
                                .size(12.0)
                                .strong()
                                .color(C_TEXT),
                        );
                        if peer.is_host {
                            egui::Frame::new()
                                .fill(C_BLUE.gamma_multiply(0.45))
                                .stroke(egui::Stroke::new(1.0, C_BLUE_BRIGHT))
                                .corner_radius(egui::CornerRadius::same(3))
                                .inner_margin(egui::Margin::symmetric(4, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("HOST")
                                            .size(9.0)
                                            .strong()
                                            .color(C_BLUE_BRIGHT),
                                    );
                                });
                        }
                    });

                    if let Some(selection) = &peer.active_selection {
                        ui.label(
                            egui::RichText::new(format!("Editing: {selection}"))
                                .size(10.5)
                                .color(C_MUTED),
                        );
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(ms) = peer.latency_ms {
                        let color = latency_color(ms);
                        ui.label(
                            egui::RichText::new(format!("{ms} ms"))
                                .size(10.5)
                                .monospace()
                                .color(color),
                        );
                    } else {
                        ui.label(egui::RichText::new("live").size(10.5).color(C_GREEN_OK));
                    }
                });
            });
        });
}

fn status_pill_style(
    connected: bool,
    is_hosting: bool,
) -> (&'static str, egui::Color32, egui::Color32, egui::Color32) {
    if connected {
        let label = if is_hosting { "HOSTING" } else { "CONNECTED" };
        (label, C_GREEN_OK, C_GREEN_BG, C_GREEN_BORDER)
    } else {
        ("OFFLINE", C_MUTED, C_BG_INPUT, C_BORDER)
    }
}

fn latency_color(ms: u32) -> egui::Color32 {
    if ms < 50 {
        C_GREEN_OK
    } else if ms < 120 {
        C_AMBER
    } else {
        C_DANGER_TEXT
    }
}

fn format_sync_seq(seq: u64) -> String {
    format!("#{seq:06}")
}

fn peer_initials(display_name: &str) -> String {
    let mut chars = String::with_capacity(2);
    for word in display_name.split_whitespace().take(2) {
        if let Some(c) = word.chars().next() {
            for upper in c.to_uppercase() {
                chars.push(upper);
            }
        }
    }
    if chars.is_empty() {
        "?".to_owned()
    } else {
        chars.chars().take(2).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_is_offline_with_sensible_defaults() {
        let state = CollabUiState::default();
        assert!(!state.connected);
        assert!(!state.is_hosting);
        assert_eq!(state.sync_seq, 0);
        assert!(state.peers.is_empty());
        assert!(state.can_connect());
        assert_eq!(state.pending_action, None);
    }

    #[test]
    fn can_connect_rejects_blank_inputs() {
        let mut state = CollabUiState {
            host_address: "   ".to_owned(),
            ..Default::default()
        };
        assert!(!state.can_connect());

        state.host_address = "127.0.0.1:7878".to_owned();
        state.display_name = String::new();
        assert!(!state.can_connect());
    }

    #[test]
    fn connect_and_disconnect_transitions_update_state() {
        let mut state = CollabUiState::default();
        state
            .peers
            .push(CollabPeer::new("p1", "Alice").with_host(true));

        state.mark_connected(true);
        assert!(state.connected);
        assert!(state.is_hosting);
        assert_eq!(state.peers.len(), 1);

        state.mark_disconnected();
        assert!(!state.connected);
        assert!(!state.is_hosting);
        assert!(state.peers.is_empty());
    }

    #[test]
    fn status_pill_uses_green_when_connected_and_muted_when_offline() {
        let (label_off, fg_off, _, _) = status_pill_style(false, false);
        assert_eq!(label_off, "OFFLINE");
        assert_eq!(fg_off, C_MUTED);

        let (label_conn, fg_conn, _, _) = status_pill_style(true, false);
        assert_eq!(label_conn, "CONNECTED");
        assert_eq!(fg_conn, C_GREEN_OK);

        let (label_host, fg_host, _, _) = status_pill_style(true, true);
        assert_eq!(label_host, "HOSTING");
        assert_eq!(fg_host, C_GREEN_OK);
    }

    #[test]
    fn format_sync_seq_zero_pads_to_six_digits() {
        assert_eq!(format_sync_seq(0), "#000000");
        assert_eq!(format_sync_seq(42), "#000042");
        assert_eq!(format_sync_seq(1_234_567), "#1234567");
    }

    #[test]
    fn peer_initials_handles_various_names() {
        assert_eq!(peer_initials("Alice Vance"), "AV");
        assert_eq!(peer_initials("bob"), "B");
        assert_eq!(peer_initials("   "), "?");
        assert_eq!(peer_initials("One Two Three"), "OT");
    }

    #[test]
    fn latency_color_tiers() {
        assert_eq!(latency_color(12), C_GREEN_OK);
        assert_eq!(latency_color(75), C_AMBER);
        assert_eq!(latency_color(200), C_DANGER_TEXT);
    }

    #[test]
    fn show_collab_panel_renders_offline_and_connected_states() {
        let ctx = egui::Context::default();
        let mut state = CollabUiState::default();

        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show_collab_panel(ui, &mut state);
            });
        });
        out.textures_delta.clear();

        state.mark_connected(true);
        state.sync_seq = 128;
        state.peers = vec![
            CollabPeer::new("host", "Alex Mercer")
                .with_host(true)
                .with_latency_ms(14)
                .with_active_selection("Directional Light"),
            CollabPeer::new("guest", "Sam Lee")
                .with_accent_color([52, 211, 153])
                .with_latency_ms(88),
        ];

        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show_collab_panel(ui, &mut state);
            });
        });
        out.textures_delta.clear();
    }
}
