//! What an editor reports back, whichever toolkit draws it.

use crate::graph::{ConnectError, Connection, ConnectionId, NodeId};

/// Something the editor did, reported back so the host app can react.
#[derive(Clone, Debug)]
pub enum EditorAction {
    NodeAdded(NodeId),
    NodesRemoved(Vec<NodeId>),
    NodesMoved(Vec<NodeId>),
    Connected(ConnectionId),
    Disconnected(Connection),
    /// An inline socket value was edited.
    InputChanged {
        node: NodeId,
        socket: String,
    },
    /// A node parameter was edited.
    ParamChanged {
        node: NodeId,
        param: String,
    },
    NodeRenamed(NodeId),
    /// A node's comment was written, changed or cleared.
    NodeCommented(NodeId),
    SelectionChanged,
    /// `Ctrl+G`: make a group of the selection. The editor has no library to
    /// register one in, so it asks.
    GroupSelection(Vec<NodeId>),
    /// `Alt+G` or the node menu put these groups' nodes back in the graph.
    /// Sent after the [`NodesRemoved`](Self::NodesRemoved) and
    /// [`NodeAdded`](Self::NodeAdded) that describe the change.
    Ungrouped {
        groups: Vec<NodeId>,
        nodes: Vec<NodeId>,
    },
    /// A node was double-clicked below its header: open what is inside it,
    /// if it is a group. Sent for every node, because the editor has no
    /// library to ask.
    EnterGroup(NodeId),
    /// `Escape` with nothing in flight: go back out of the group being
    /// edited, if one is.
    LeaveGroup,
    /// A drag was released on an incompatible socket.
    ConnectionRejected(ConnectError),
    /// One of the entries an editor was given for its node context menu was
    /// picked.
    NodeMenu {
        node: NodeId,
        item: String,
    },
}

impl EditorAction {
    /// Whether this action changed the graph's contents, as opposed to just the
    /// view or the selection.
    pub fn is_edit(&self) -> bool {
        !matches!(
            self,
            Self::SelectionChanged
                | Self::ConnectionRejected(_)
                | Self::NodesMoved(_)
                | Self::NodeMenu { .. }
        )
    }
}
