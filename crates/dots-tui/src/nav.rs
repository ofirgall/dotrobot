//! The navigation stack (design D3): what each column shows is a [`Node`]. Opening an item pushes
//! its node, going back pops it.

/// The views of the views column, in order (`1`-`9` jump to them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewId {
    Home,
    Bundles,
    Packages,
    Files,
    Todo,
    History,
    Sources,
    Machine,
    Overrides,
}

impl ViewId {
    pub const ALL: [ViewId; 9] = [
        ViewId::Home,
        ViewId::Bundles,
        ViewId::Packages,
        ViewId::Files,
        ViewId::Todo,
        ViewId::History,
        ViewId::Sources,
        ViewId::Machine,
        ViewId::Overrides,
    ];

    pub fn title(self) -> &'static str {
        match self {
            ViewId::Home => "Home",
            ViewId::Bundles => "Bundles",
            ViewId::Packages => "Packages",
            ViewId::Files => "Files",
            ViewId::Todo => "Todo",
            ViewId::History => "History",
            ViewId::Sources => "Sources",
            ViewId::Machine => "Machine",
            ViewId::Overrides => "Overrides",
        }
    }

    pub fn index(self) -> usize {
        ViewId::ALL.iter().position(|v| *v == self).unwrap_or(0)
    }
}

/// One thing a column can show.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Node {
    /// The views column (the root of the stack).
    Views,
    /// A view's list.
    View(ViewId),
    Package(String),
    Bundle(String),
    Todo(String),
    File(String),
    /// A run of `dots log`, by run id.
    Run(String),
    Override(String),
    Source(String),
    /// The result of a read-only command typed on the `:` command line.
    Command(Vec<String>),
}

impl Node {
    /// A stable key for per-node state (cursor, scroll, filter).
    pub fn key(&self) -> String {
        format!("{self:?}")
    }

    /// The short name used in the breadcrumb.
    pub fn crumb(&self) -> String {
        match self {
            Node::Views => "dots".into(),
            Node::View(v) => v.title().into(),
            Node::Package(n)
            | Node::Bundle(n)
            | Node::Todo(n)
            | Node::File(n)
            | Node::Run(n)
            | Node::Override(n)
            | Node::Source(n) => n.clone(),
            Node::Command(argv) => format!("dots {}", argv.join(" ")),
        }
    }
}
