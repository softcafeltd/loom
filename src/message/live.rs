use loom_core::domain::grpc::GrpcSource;
use loom_core::domain::mqtt::{MqttVersion, PayloadFormat, Qos};
use loom_http::grpc::GrpcMethod;
use tokio::sync::mpsc;

/// The list of a live connection's messages in the tab in front.
#[derive(Debug, Clone)]
pub(crate) enum LogMsg {
    FilterEdited(String),
    Paused(bool),
    RowPressed(u64),
    DetailClosed,
    DetailEdited(iced::widget::text_editor::Action),
    Copied,
    Scrolled { offset: f32, is_at_end: bool },
}

/// What a connection that stays open brought.
#[derive(Debug, Clone)]
pub(crate) enum LiveEvent {
    Opened(crate::state::live::LiveHandle),
    Failed(String),
    Received(crate::state::message_log::LogEntry),
    /// An answer to what was sent, or a note; shown whatever is listened to.
    Answered(crate::state::message_log::LogEntry),
    /// Over, with the reason when nobody asked for it.
    Closed(Option<String>),
}

#[derive(Debug, Clone)]
pub(crate) enum LiveMsg {
    Connected,
    Disconnected,
    Happened {
        tab_id: String,
        session: u64,
        event: LiveEvent,
    },
    SocketIo(SocketIoEdit),
    Mqtt(MqttEdit),
}

#[derive(Debug, Clone)]
pub(crate) enum GrpcMsg {
    SourceSelected(GrpcSource),
    PickFiles,
    FilesPicked(Vec<String>),
    FileRemoved(usize),
    PickImportPath,
    ImportPathPicked(String),
    ImportPathRemoved(usize),
    MethodTyped(String),
    MethodPicked(String),
    FillExample,
    /// Sends the typed message on the open call.
    SendMessage,
    EndStream,
    Load,
    Loaded {
        tab_id: String,
        generation: u64,
        methods: Result<Vec<GrpcMethod>, String>,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum MqttEdit {
    VersionSelected(MqttVersion),
    ClientId(String),
    Username(String),
    Password(String),
    CleanSession(bool),
    KeepAlive(String),
    WillToggled(bool),
    Will(MessageEdit),
    SubscriptionAdded,
    SubscriptionRemoved(usize),
    SubscriptionFilter(usize, String),
    SubscriptionQos(usize, Qos),
    SubscriptionToggled(usize),
    SubscriptionSubmitted(usize),
    Publish(MessageEdit),
    Published,
}

#[derive(Debug, Clone)]
pub(crate) enum MessageEdit {
    Topic(String),
    Payload(iced::widget::text_editor::Action),
    FormatSelected(PayloadFormat),
    QosSelected(Qos),
    Retain(bool),
}

#[derive(Debug, Clone)]
pub(crate) enum SocketIoEdit {
    Namespace(String),
    Listen(String),
    Auth(iced::widget::text_editor::Action),
    EventName(String),
    Args(iced::widget::text_editor::Action),
    WantsAck(bool),
    Emitted,
}

#[derive(Debug, Clone)]
/// Events from a tab's WebSocket stream. Each carries the tab it belongs to:
/// a background tab's socket must never write into whichever tab is in front.
pub(crate) enum WsMsg {
    TextFrame {
        tab_id: String,
        text: String,
    },
    BinaryFrame {
        tab_id: String,
        data: Vec<u8>,
    },
    Disconnected {
        tab_id: String,
    },
    Error {
        tab_id: String,
        error: String,
    },
    Handshake {
        tab_id: String,
        sender: mpsc::Sender<String>,
    },
}
