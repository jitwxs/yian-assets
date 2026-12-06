use rust_i18n::t;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use store::Store;

/// 本机数据库的共享句柄。数据库打不开时仍然可以运行，只是什么都存不下来。
#[derive(Clone)]
pub struct Storage {
    inner: Rc<Inner>,
}

struct Inner {
    store: Option<RefCell<Store>>,
    problem: Option<String>,
    backup_dir: Option<PathBuf>,
}

impl Storage {
    /// 打开应用数据目录里的数据库。
    pub fn open_default() -> Self {
        let Some(path) = Store::default_path() else {
            return Self::unavailable(t!("error.no_data_dir"));
        };
        match Store::open(&path) {
            Ok(store) => Self::from_store(store, Store::default_backup_dir()),
            Err(error) => Self::unavailable(error.to_string()),
        }
    }

    pub fn from_store(store: Store, backup_dir: Option<PathBuf>) -> Self {
        Self {
            inner: Rc::new(Inner {
                store: Some(RefCell::new(store)),
                problem: None,
                backup_dir,
            }),
        }
    }

    /// 内存数据库，不落盘。给测试和演示用。
    pub fn in_memory(backup_dir: Option<PathBuf>) -> Self {
        let store = Store::open_in_memory().expect("an in-memory database always opens");
        Self::from_store(store, backup_dir)
    }

    pub fn unavailable(problem: impl Into<String>) -> Self {
        Self {
            inner: Rc::new(Inner {
                store: None,
                problem: Some(problem.into()),
                backup_dir: None,
            }),
        }
    }

    /// 数据库不可用的原因。
    pub fn problem(&self) -> Option<&str> {
        self.inner.problem.as_deref()
    }

    pub fn backup_dir(&self) -> Option<&Path> {
        self.inner.backup_dir.as_deref()
    }

    /// 在数据库上做一件事。数据库不可用时返回 `None`。
    pub fn with<R>(&self, work: impl FnOnce(&mut Store) -> R) -> Option<R> {
        let store = self.inner.store.as_ref()?;
        Some(work(&mut store.borrow_mut()))
    }
}
