mod slide;

use std::cmp::Reverse;

use chrono::Local;
use gdk4::Monitor;
use glib::ControlFlow;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use relm4::{factory::FactoryVecDeque, prelude::*};
use slide::{PANEL_MARGIN, PanelSlide};

use crate::{
    analog_clock::AnalogClock,
    notifications::{
        NOTIFICATIONS_STATE,
        card::{NotificationCard, NotificationCardOutput},
        types::{InvokedAction, Notification},
    },
    settings,
};

#[derive(Debug)]
pub struct ActionPanel {
    // stored to keep the monitor object alive for the layer-shell window
    monitor: Monitor,
    visible: bool,
    has_notifications: bool,
    cards: FactoryVecDeque<NotificationCard>,
    slide: PanelSlide,
    // kept alive so the analog clock keeps drawing
    clock: Controller<AnalogClock>,
    clock_timer: Option<glib::SourceId>,
}

#[derive(Debug)]
pub enum ActionPanelMsg {
    Toggle,
    DismissAll,
    // payload is unused; the cards are rebuilt directly from the global
    StateUpdate,
    DismissNotification(u32),
    NotificationAction(InvokedAction),
}

/// Formats the current time as a 12-hour clock string (e.g. "2:34 PM").
fn format_time() -> String {
    Local::now().format("%-I:%M %P").to_string()
}

/// Formats the current date as a full readable string (e.g. "Sunday, May 10,
/// 2026").
fn format_date() -> String {
    Local::now().format("%A, %B %-d, %Y").to_string()
}

impl ActionPanel {
    /// Rebuilds the notification cards from the global state, newest first.
    fn sync_cards(&mut self) {
        let state = NOTIFICATIONS_STATE.read();
        self.has_notifications = !state.notifications.is_empty();

        let mut notifications: Vec<&Notification> = state.notifications.values().collect();
        // timestamps are whole seconds, so ties are broken by id (newer
        // first)
        notifications.sort_by_key(|n| Reverse((n.timestamp, n.id)));

        let mut guard = self.cards.guard();
        guard.clear();
        for notification in notifications {
            guard.push_back(notification.clone());
        }
    }
}

#[relm4::component(pub)]
impl SimpleComponent for ActionPanel {
    type Init = Monitor;
    type Input = ActionPanelMsg;
    type Output = ();

    view! {
        #[root]
        window = gtk4::Window {
            set_title: Some("cadenza action panel"),
            set_visible: false,
            set_width_request: settings::get_config().notifications.center_width,

            gtk4::Box {
                set_css_classes: &["action-panel", "background"],
                set_orientation: gtk4::Orientation::Vertical,
                set_hexpand: true,
                set_vexpand: true,

                // horizontal row holding both the analog clock and the
                // digital clock/date
                gtk4::Box {
                    set_orientation: gtk4::Orientation::Horizontal,
                    set_spacing: 16,
                    set_margin_all: 16,
                    set_margin_bottom: 12,

                    #[local_ref]
                    clock_widget -> gtk4::DrawingArea {},

                    // vertical stack for the digital time and date
                    gtk4::Box {
                        set_orientation: gtk4::Orientation::Vertical,
                        set_valign: gtk4::Align::Center,

                        #[name(time_label)]
                        gtk4::Label {
                            set_label: &format_time(),
                            set_css_classes: &["big-clock"],
                            set_halign: gtk4::Align::Start,
                        },

                        #[name(date_label)]
                        gtk4::Label {
                            set_label: &format_date(),
                            set_css_classes: &["date-label"],
                            set_halign: gtk4::Align::Start,
                        },
                    },
                },

                gtk4::Button {
                    set_label: "Clear all",
                    set_halign: gtk4::Align::End,
                    #[watch]
                    set_visible: model.has_notifications,
                    connect_clicked => ActionPanelMsg::DismissAll,
                },

                #[local_ref]
                cards_widget -> gtk4::Box {
                    set_orientation: gtk4::Orientation::Vertical,
                    set_spacing: 8,
                },
            },
        }
    }

    fn init(
        monitor: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        // subscribe to the global notifications state; payload ignored —
        // the cards are rebuilt from the global on each notification
        NOTIFICATIONS_STATE.subscribe(sender.input_sender(), |_| ActionPanelMsg::StateUpdate);

        let cards = FactoryVecDeque::builder()
            .launch(gtk4::Box::default())
            .forward(sender.input_sender(), |output| match output {
                NotificationCardOutput::Dismiss(id) => ActionPanelMsg::DismissNotification(id),
                NotificationCardOutput::Action(action) => {
                    ActionPanelMsg::NotificationAction(action)
                }
            });
        let clock = AnalogClock::builder()
            .launch(settings::get_config().tiles.analog_clock_radius)
            .detach();

        let mut model = ActionPanel {
            slide: PanelSlide::new(&root),
            monitor,
            visible: false,
            has_notifications: false,
            cards,
            clock,
            clock_timer: None,
        };

        // set up layer shell properties
        root.init_layer_shell();
        root.set_monitor(Some(&model.monitor));
        root.set_namespace(Some("action-panel"));
        root.set_layer(Layer::Top);
        root.set_anchor(Edge::Top, true);
        root.set_anchor(Edge::Right, true);
        root.set_margin(Edge::Top, PANEL_MARGIN);
        root.set_margin(Edge::Bottom, PANEL_MARGIN);

        let cards_widget = model.cards.widget();
        let clock_widget = model.clock.widget();
        let widgets = view_output!();

        // update the digital clock and date labels every second; weak refs
        // keep the timer from holding the labels alive
        let time_label = widgets.time_label.downgrade();
        let date_label = widgets.date_label.downgrade();
        model.clock_timer = Some(glib::timeout_add_local(
            std::time::Duration::from_secs(1),
            move || {
                let (Some(time_label), Some(date_label)) =
                    (time_label.upgrade(), date_label.upgrade())
                else {
                    return ControlFlow::Break;
                };
                time_label.set_label(&format_time());
                date_label.set_label(&format_date());
                ControlFlow::Continue
            },
        ));

        ComponentParts { model, widgets }
    }

    fn update(&mut self, msg: Self::Input, _sender: ComponentSender<Self>) {
        match msg {
            ActionPanelMsg::Toggle => {
                let next = !self.visible;
                tracing::debug!(visible = next, "notification center toggled");
                self.visible = next;
                if next {
                    self.sync_cards();
                }
            }
            ActionPanelMsg::DismissAll => {
                tracing::debug!("notification center dismiss-all triggered");
                crate::notifications::clear_all();
            }
            ActionPanelMsg::StateUpdate => {
                if self.visible {
                    self.sync_cards();
                }
            }
            ActionPanelMsg::DismissNotification(id) => {
                tracing::trace!(notification.id = id, "notification dismissed from center");
                crate::notifications::dismiss(id);
            }
            ActionPanelMsg::NotificationAction(action) => {
                tracing::trace!(
                    notification.id = action.id,
                    action = %action.key,
                    "notification action invoked from center"
                );
                crate::notifications::invoke_action(action);
            }
        }
    }

    fn post_view() {
        if model.visible {
            // after the cards are built, so the window is sized for them
            model.slide.slide_in();
        } else {
            // the window is unmapped once the slide-out finishes
            model.slide.slide_out();
        }
    }

    fn shutdown(&mut self, widgets: &mut Self::Widgets, _output: relm4::Sender<Self::Output>) {
        // dropping the controller doesn't destroy a toplevel, so the panel
        // would otherwise outlive its bar and jump to another output
        widgets.window.destroy();

        // the labels are still alive here, so the timer hasn't broken out
        // on its own and removing it can't fail
        if let Some(clock_timer) = self.clock_timer.take() {
            clock_timer.remove();
        }
    }
}
