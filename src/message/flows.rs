use super::request::CheckEdit;
use super::run::RunChanges;

/// The flow editor.
#[derive(Debug, Clone)]
pub(crate) enum FlowMsg {
    Closed,
    /// From a field back to the canvas, then nothing selected, then closed.
    Escaped,
    /// Something other than the canvas was pressed.
    CanvasLeft,
    NodeSelected(Option<loom_core::flow::NodeId>),
    ProblemPressed(Option<loom_core::flow::NodeId>),
    /// Looks at a step of the run, by its number.
    StepShown(usize),
    SelectionMoved {
        backwards: bool,
    },
    InspectorOpened,
    /// The response body of the selected node.
    BodyCopied,
    CanvasResized(iced::Size),
    View(ViewChange),
    Undone,
    Redone,
    Edited(FlowEdit),
    ScriptEdited(iced_code_editor::Message),
    Run(FlowRunMsg),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ViewChange {
    To(crate::state::flows::Viewport),
    ZoomedIn,
    ZoomedOut,
    Fitted,
}

#[derive(Debug, Clone)]
pub(crate) enum FlowEdit {
    Named(String),
    NodeAdded(crate::state::flows::NodeChoice),
    /// A request of the tree let go over the canvas, at a point of the flow.
    RequestDropped {
        request_id: String,
        at: iced::Point,
    },
    NodeMoved {
        node: loom_core::flow::NodeId,
        to: iced::Point,
    },
    /// Moves the selected node by grid steps, five of them when `far`.
    Nudged {
        right: i8,
        down: i8,
        far: bool,
    },
    NodeDeleted,
    /// Leads a port to a node, or nowhere.
    Connected {
        from: loom_core::flow::NodeId,
        port: loom_core::flow::Port,
        to: Option<loom_core::flow::NodeId>,
    },
    /// Starts the flow at the selected node.
    StartChosen,
    Node(NodeEdit),
}

/// An edit of the selected node.
#[derive(Debug, Clone)]
pub(crate) enum NodeEdit {
    Named(String),
    RequestChosen { id: String, name: String },
    Check(CheckEdit),
    Delayed(String),
    AssignmentAdded,
    AssignmentRemoved(usize),
    Assignment(usize, AssignmentEdit),
    VariableNamed(String),
    PathChanged(String),
    ItemNamed(String),
}

#[derive(Debug, Clone)]
pub(crate) enum AssignmentEdit {
    Scope(loom_core::checks::VariableScope),
    Name(String),
    Value(String),
}

#[derive(Debug, Clone)]
pub(crate) enum FlowRunMsg {
    /// An environment id; empty runs without one.
    EnvironmentChosen(String),
    ProtectionAcknowledged,
    KeepChangesToggled,
    Started,
    Stopped,
    Events {
        generation: u64,
        events: Vec<crate::state::flows::RunEvent>,
    },
    Finished {
        generation: u64,
        changes: Box<RunChanges>,
    },
}
