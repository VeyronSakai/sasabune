use serde::Serialize;

/// 検査で見つかった問題 1 件。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Diagnostic {
    /// アセットのフォルダから見たファイルのパス。
    pub file: String,
    /// ファイルの中の場所。例: `root.children[0].components.Health`
    pub at: String,
    /// 文言が変わっても変わらない、問題の種類。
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
