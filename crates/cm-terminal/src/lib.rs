//! GUI-independent terminal sessions, tabs, and split layout management.

pub mod manager;
pub mod session;

pub use manager::{
    DropEdge, LayoutError, LayoutManager, PaneId, PaneNode, SplitAxis, SplitId, TabId,
};
pub use session::{
    CellSnapshot, ColorSnapshot, CursorSnapshot, RenderSnapshot, SessionActivity, SessionState,
    TerminalModes, TerminalResizeHandle, TerminalSession, TimelineJumpResult,
};
