use serde::Serialize;

/// A single problem found by a check.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Diagnostic {
    /// The file path relative to the asset folder.
    pub file: String,
    /// The location within the file. Example: `root.children[0].components.Health`
    pub at: String,
    /// The kind of problem, which stays the same even if the wording changes.
    pub code: &'static str,
    pub message: String,
}

impl Diagnostic {
    pub(crate) fn new(
        file: &str,
        at: impl Into<String>,
        code: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self { file: file.into(), at: at.into(), code, message: message.into() }
    }
}
