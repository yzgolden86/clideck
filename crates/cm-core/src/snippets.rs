use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::Result;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptSnippet {
    pub id: String,
    pub title: String,
    pub category: String,
    pub content: String,
    pub pinned: bool,
    pub updated_at: String,
}

impl PromptSnippet {
    pub fn new(title: String, category: String, content: String, pinned: bool) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title,
            category,
            content,
            pinned,
            updated_at: crate::model::timestamp(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnippetStore {
    pub snippets: Vec<PromptSnippet>,
}

impl SnippetStore {
    pub fn default_presets() -> Self {
        let presets = [
            (
                "先出方案再动手",
                "规划",
                "请先分析根因并给出清晰方案与改动清单，等我确认后再修改代码。",
                true,
            ),
            (
                "代码审查与风险排查",
                "代码",
                "请系统审查当前改动：检查边界条件、内存占用、并发安全与潜在回归风险，按严重程度列出问题。",
                true,
            ),
            (
                "学术中文润色",
                "润色",
                "请润色以下段落：保持专业术语准确、逻辑连贯紧凑，消除翻译腔与冗余表述，直接给出修改稿与关键改动说明。",
                false,
            ),
            (
                "补充单元与边界测试",
                "代码",
                "请为刚才的核心逻辑补充覆盖正常路径、边界值与异常输入的单元测试，并运行全量测试确认通过。",
                false,
            ),
            (
                "定位报错根因",
                "排障",
                "请结合上下文定位以下报错的根本原因，不要盲目绕过，给出最小且彻底的修复方案：\n",
                false,
            ),
        ];
        let mut store = Self {
            snippets: presets
                .into_iter()
                .map(|(title, category, content, pinned)| {
                    PromptSnippet::new(title.into(), category.into(), content.into(), pinned)
                })
                .collect(),
        };
        store.sort();
        store
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let contents = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(Self::default_presets());
            }
            Err(error) => return Err(error.into()),
        };
        let mut store: Self = serde_json::from_str(&contents)?;
        store.sort();
        Ok(store)
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let contents = serde_json::to_vec_pretty(self)?;
        let path = path.as_ref();
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(directory)?;
        let temporary = directory.join(format!(".snippets-{}.tmp", uuid::Uuid::new_v4()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)?;
        let write_result = file
            .write_all(&contents)
            .and_then(|()| file.sync_all());
        drop(file);
        let result = write_result.and_then(|()| fs::rename(&temporary, path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
        Ok(())
    }

    pub fn upsert(&mut self, snippet: PromptSnippet) {
        if let Some(existing) = self.snippets.iter_mut().find(|item| item.id == snippet.id) {
            *existing = snippet;
        } else {
            self.snippets.push(snippet);
        }
        self.sort();
    }

    pub fn delete(&mut self, id: &str) -> bool {
        let old_len = self.snippets.len();
        self.snippets.retain(|item| item.id != id);
        old_len != self.snippets.len()
    }

    pub fn toggle_pin(&mut self, id: &str) -> bool {
        let Some(snippet) = self.snippets.iter_mut().find(|item| item.id == id) else {
            return false;
        };
        snippet.pinned = !snippet.pinned;
        snippet.updated_at = crate::model::timestamp();
        self.sort();
        true
    }

    pub fn categories(&self) -> Vec<String> {
        let mut categories: Vec<_> = self
            .snippets
            .iter()
            .map(|snippet| snippet.category.clone())
            .filter(|category| !category.trim().is_empty())
            .collect();
        categories.sort();
        categories.dedup();
        categories
    }

    fn sort(&mut self) {
        self.snippets.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_store_loads_five_starter_prompts() {
        let directory = tempfile::tempdir().unwrap();
        let store = SnippetStore::load(directory.path().join("snippets.json")).unwrap();
        assert_eq!(store.snippets.len(), 5);
        assert_eq!(store.snippets[0].title, "代码审查与风险排查");
        assert!(store.snippets[0].pinned);
        assert!(store.snippets.iter().any(|item| item.content.ends_with('\n')));
    }

    #[test]
    fn crud_pin_sort_and_atomic_round_trip_persistence() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested/snippets.json");
        let mut store = SnippetStore::default();
        let make = |id: &str, title: &str, pinned| PromptSnippet {
            id: id.into(),
            title: title.into(),
            category: "代码".into(),
            content: "多行\n提示".into(),
            pinned,
            updated_at: "now".into(),
        };
        store.upsert(make("b", "乙", false));
        store.upsert(make("a", "甲", true));
        store.upsert(make("b", "丙", false));
        assert_eq!(store.snippets[0].id, "a");
        assert_eq!(store.snippets[1].title, "丙");
        assert!(store.toggle_pin("b"));
        assert_eq!(store.snippets[0].id, "b");
        assert_eq!(store.categories(), ["代码"]);
        store.save(&path).unwrap();
        assert_eq!(SnippetStore::load(&path).unwrap(), store);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        assert!(store.delete("a"));
        assert!(!store.delete("missing"));
    }
}
