use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::{fs, io};

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize};

thread_local! {
    static SEEN: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// アセットのフォルダから見たファイルのパス。コンポーネントのどこに書いても、検査で存在が確かめられる。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct AssetPath(String);

impl AssetPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `read` の間に読み込まれたパスを集める。
    pub(crate) fn collect<R>(read: impl FnOnce() -> R) -> (R, Vec<String>) {
        SEEN.set(Some(Vec::new()));
        let result = read();
        (result, SEEN.take().unwrap_or_default())
    }
}

impl<'de> Deserialize<'de> for AssetPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let path = String::deserialize(deserializer)?;
        SEEN.with_borrow_mut(|seen| {
            if let Some(seen) = seen {
                seen.push(path.clone());
            }
        });
        Ok(Self(path))
    }
}

impl JsonSchema for AssetPath {
    fn schema_name() -> Cow<'static, str> {
        "AssetPath".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "description": "アセットのフォルダから見たファイルのパス" })
    }
}

/// アセットのフォルダにあるファイルの一覧。
///
/// 存在の確認は一覧との文字列の比較で行う。macOS は大文字と小文字を区別しないことが多く、
/// ファイルシステムに尋ねると、Linux や Android でだけ壊れる参照を見逃す。
#[derive(Clone)]
pub struct Assets {
    source: Source,
    files: Rc<BTreeSet<String>>,
}

type Reader = Rc<dyn Fn(&str) -> io::Result<Vec<u8>>>;

#[derive(Clone)]
enum Source {
    Folder(PathBuf),
    Custom(Reader),
}

impl Assets {
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        let mut files = BTreeSet::new();
        list(&root, "", &mut files)?;
        Ok(Self { source: Source::Folder(root), files: files.into() })
    }

    /// フォルダとして開けない場所から読む。Android の APK で使う。
    pub fn custom(
        files: impl IntoIterator<Item = String>,
        read: impl Fn(&str) -> io::Result<Vec<u8>> + 'static,
    ) -> Self {
        Self { source: Source::Custom(Rc::new(read)), files: Rc::new(files.into_iter().collect()) }
    }

    /// ファイルのパスの一覧。
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(String::as_str)
    }

    pub fn contains(&self, path: &str) -> bool {
        self.files.contains(path)
    }

    pub fn scenes(&self) -> impl Iterator<Item = &str> {
        self.files().filter(|path| path.ends_with(".scene.json"))
    }

    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        match &self.source {
            Source::Folder(root) => fs::read(root.join(path)),
            Source::Custom(read) => read(path),
        }
    }
}

fn list(dir: &Path, prefix: &str, files: &mut BTreeSet<String>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().into_string().map_err(|name| {
            io::Error::other(format!("UTF-8 で表せないファイル名です: {}", name.display()))
        })?;
        if name.starts_with('.') {
            continue;
        }
        let path = format!("{prefix}{name}");
        if entry.file_type()?.is_dir() {
            list(&entry.path(), &format!("{path}/"), files)?;
        } else {
            files.insert(path);
        }
    }
    Ok(())
}
