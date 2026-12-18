//! 插件运行时生命周期协调器：解耦 `ExtensionStore` 与 `PluginRuntimeManager`。
//!
//! - 单插件变更获取全局读屏障 + 按插件 ID 的细粒度串行锁，不同插件的运行时停机互不阻塞；
//! - 全局变更（安全模式/脚本总开关/全量停机）获取全局写屏障与 `block_all_for_update`，
//!   无需访问注册表即可拦截所有在途与新发起的派发；
//! - 状态读取完全不触碰本协调器，确保权限变更或运行时停机永不阻塞状态快照读取。

use crate::extensions::runtime::PluginRuntimeManager;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

pub(crate) enum RuntimeUpdate<'a> {
    Plugin(&'a str),
    Quarantine(&'a str, u64),
    All,
}

#[derive(Default)]
pub(crate) struct RuntimeCoordinator {
    all_barrier: RwLock<()>,
    per_plugin: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl RuntimeCoordinator {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn plugin_lock(&self, plugin_id: &str) -> Arc<Mutex<()>> {
        let mut map = self.per_plugin.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(
            map.entry(plugin_id.to_owned())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    /// 在阻塞线程执行生命周期变更：先架设世代屏障并等待对应 QuickJS 实例退出，
    /// 再执行存储提交，最后释放屏障，防止旧授权在停机与落盘间隙重入。
    pub(crate) fn change_runtime<T>(
        &self,
        runtime: &PluginRuntimeManager,
        update: RuntimeUpdate<'_>,
        change: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let executor = tokio::runtime::Handle::current();
        match update {
            RuntimeUpdate::Plugin(id) | RuntimeUpdate::Quarantine(id, _) => {
                let _all_read = self.all_barrier.read().unwrap_or_else(|e| e.into_inner());
                let plugin_mutex = self.plugin_lock(id);
                let _plugin_guard = plugin_mutex.lock().unwrap_or_else(|e| e.into_inner());
                if let RuntimeUpdate::Quarantine(_, epoch) = update {
                    if runtime.capture_dispatch_epoch(id)? != epoch {
                        return Err("STALE_INSTANCE".into());
                    }
                }
                let _guard = runtime.block_plugin_for_update(id)?;
                executor.block_on(runtime.stop_instance(id));
                change()
            }
            RuntimeUpdate::All => {
                let _all_write = self.all_barrier.write().unwrap_or_else(|e| e.into_inner());
                let _guard = runtime.block_all_for_update()?;
                executor.block_on(runtime.stop_all());
                change()
            }
        }
    }
}
