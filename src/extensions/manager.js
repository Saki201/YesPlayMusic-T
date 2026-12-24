import { computed, reactive, watch } from 'vue';
import { isLoggedIn } from '@/utils/auth';
import { mobileState } from '@/utils/mobile';
import { BUILTIN_DEFAULT_ID, BUILTIN_PRESETS } from '@/extensions/builtins';
import { compileClientTheme, themeRoot } from './clientTheme';
import { validateEngineManifest, validateThemeV2 } from './themeV2';
import { compileSurface, preferenceKey } from './surface';
import { compileLayoutV2 } from './layoutV2';
import { compileMaterial, readGlassQuality } from './glassMaterial';
import { mountThemeAssets } from './themeAssets';
import { startOsdTheme } from './osdTheme';
import {
  capabilityAvailable,
  filterSupportedPermissions,
  migrateConfigCopy,
  manifestCapabilityIssues,
  validateClientLayout,
  validatePluginArchive,
} from '@/extensions/contract';
import { ExtensionRuntimeProxy } from '@/extensions/runtimeProxy';

const STORAGE_KEY = 'ypm.extensions.v1';

function profileScopeFromStore(store) {
  const data = store?.state?.data;
  const id = data?.user?.userId;
  if (id && data.loginMode === 'account' && isLoggedIn())
    return `account-${id}`;
  if (id && data.loginMode === 'username') return `username-${id}`;
  return 'guest';
}

function permissionGrant(record, grant, runtimeAvailable = false) {
  const publisher = record.manifest.publisher || '';
  if (grant?.publisher !== publisher)
    return { publisher, granted: [], revoked: [] };
  return {
    publisher,
    granted: filterSupportedPermissions(
      record.manifest,
      grant.granted,
      runtimeAvailable
    ).filter(p => !grant.revoked.includes(p)),
    revoked: grant.revoked,
  };
}

function packageCapabilities(manifest, runtimeAvailable) {
  const issues = manifestCapabilityIssues(manifest, runtimeAvailable);
  const unsupportedCapabilities = [
    ...issues.requiredPermissions.map(id => 'permission:' + id),
    ...issues.unsupportedSlots.map(id => 'slot:' + id),
    ...issues.unavailableSlots.map(id => 'unavailable-slot:' + id),
  ];
  if (manifest.manifestVersion >= 2) {
    try {
      validateEngineManifest(
        manifest,
        manifest.permissions || [],
        manifest.optionalPermissions || []
      );
    } catch {
      unsupportedCapabilities.push('invalid:themeEngine');
    }
  }
  return {
    runnable: unsupportedCapabilities.length === 0,
    unsupportedCapabilities,
    unsupportedOptionalPermissions: issues.optionalPermissions,
  };
}

function defaultState() {
  return {
    version: 1,
    safeMode: false,
    scriptsEnabled: true,
    bootPending: false,
    quarantined: [],
    selections: { desktop: {}, mobile: {} },
    builtinEnabled: {},
    packages: {},
    permissions: {},
    configs: {},
  };
}

function readWebState() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return defaultState();
    const parsed = JSON.parse(raw);
    return parsed?.version === 1
      ? { ...defaultState(), ...parsed }
      : defaultState();
  } catch {
    return defaultState();
  }
}

function writeWebState(state) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
  } catch (err) {
    console.warn('[插件] 保存本地插件状态失败', err?.name);
  }
}

function clonePreset(preset, enabled = false) {
  return {
    ...preset,
    enabled,
    generation: 1,
    pendingPermissionReview: false,
    quarantined: false,
  };
}

export class ExtensionManager {
  constructor() {
    this.state = reactive({
      glassQuality: readGlassQuality(),
      ready: false,
      safeMode: false,
      scriptsEnabled: true,
      runtimeCapabilities: { available: false, backend: null },
      quarantined: [],
      profile: 'guest',
      selections: {
        desktop: {},
        mobile: {},
      },
      packages: BUILTIN_PRESETS.map(p => clonePreset(p, false)),
      slotErrors: {},
      pluginViewStates: {},
      runtimeDiagnostics: {},
      userTokenOverrides: {},
      lastError: null,
    });
    // 一套布局只解析一次。所有列表行共享同一份只读解析结果。
    this._interface = computed(() => {
      if (this.currentPlatform !== 'desktop' || this.state.safeMode)
        return null;
      const result = this.resolveSlot('desktop', 'client.interface');
      if (
        result.mode !== 'plugin' ||
        result.plugin.id !==
          this.getSelectedPluginId('desktop', 'theme.tokens') ||
        !this.activeEngine
      )
        return null;
      return result;
    });
    this._store = null;
    this._invoke = null;
    this._webStore = null;
    this._styleElements = new Map();
    this._assetScopes = new Map();
    this._resources = {
      slotMounts: 0,
      subscriptions: 0,
      timers: 0,
    };
    this._runtimeProxy = new ExtensionRuntimeProxy(this);
    this._stops = [];
    this._nativeQueue = Promise.resolve();
    this._nativeBlocks = new Map();
    this._lifecycle = 0;
  }

  get currentPlatform() {
    return mobileState.isMobile ? 'mobile' : 'desktop';
  }

  get activeInterface() {
    return this._interface.value;
  }

  get activeEngine() {
    const platform = this.currentPlatform;
    if (this.state.safeMode) return null;
    const pkg = this.getPlugin(
      this.getSelectedPluginId(platform, 'theme.tokens')
    );
    if (
      !(pkg?.manifestVersion >= 2) ||
      !pkg.enabled ||
      pkg.quarantined ||
      pkg.runnable === false ||
      !this.supportsTheme(pkg, platform) ||
      this.state.slotErrors[platform + ':theme.tokens']?.pluginId === pkg.id
    )
      return null;
    return pkg.themeEngine;
  }

  setGlassQuality(quality) {
    if (!['theme', 'off', 'standard', 'high'].includes(quality)) return;
    this.state.glassQuality = quality;
    try {
      localStorage.setItem('ypm.glassQuality', quality);
    } catch {
      // 存储不可用时仅本次会话生效。
    }
    this.applyGlobalThemeTokens();
  }

  getResourceStats() {
    const domStyles =
      typeof document !== 'undefined'
        ? document.querySelectorAll('style[data-ypm-ext-theme]').length
        : 0;
    return {
      styleTags: this._styleElements.size,
      domStyleTags: domStyles,
      slotMounts: this._resources.slotMounts,
      subscriptions: this._resources.subscriptions,
      timers: this._resources.timers,
      runtimes: this._runtimeProxy.getActiveRuntimeCount(),
    };
  }

  getPluginViewState(pluginId) {
    return this.state.pluginViewStates[pluginId] || {};
  }

  setPluginViewState(pluginId, nextState) {
    this.state.pluginViewStates[pluginId] = { ...(nextState || {}) };
  }

  clearPluginViewState(pluginId) {
    delete this.state.pluginViewStates[pluginId];
  }

  clearAllPluginViewStates() {
    this.state.pluginViewStates = {};
  }

  canDispatchScript(pluginId) {
    return this._runtimeProxy.canDispatch(pluginId);
  }

  dispatchPluginAction(pluginId, command, snapshot = null) {
    return this._runtimeProxy.dispatchAction(pluginId, command, snapshot);
  }

  notifyPluginSnapshot(pluginId, snapshot) {
    return this._runtimeProxy.notifySnapshot(pluginId, snapshot);
  }

  async quarantinePlugin(pluginId, reason = 'RUNTIME_FAULT') {
    this._stopScript(pluginId);
    const pkg = this.getPlugin(pluginId);
    if (pkg) {
      pkg.enabled = false;
      pkg.quarantined = true;
      pkg.generation = (pkg.generation || 1) + 1;
    }
    if (!this.state.quarantined.includes(pluginId)) {
      this.state.quarantined = [...this.state.quarantined, pluginId];
    }
    if (!this._invoke) {
      const ws = this._webStore || readWebState();
      if (ws.packages[pluginId]) {
        ws.packages[pluginId].enabled = false;
        ws.packages[pluginId].generation =
          (ws.packages[pluginId].generation || 1) + 1;
      }
      ws.quarantined = Array.from(
        new Set([...(ws.quarantined || []), pluginId])
      );
      writeWebState(ws);
      this._webStore = ws;
    }
    this.state.lastError = `插件 ${pluginId} 已因异常自动隔离（${reason}）`;
    await this._nativeQueue;
  }

  trackResource(kind, delta) {
    if (Object.hasOwn(this._resources, kind)) {
      this._resources[kind] = Math.max(0, this._resources[kind] + delta);
    }
  }

  async init(store, options = {}) {
    this.dispose();
    const lifecycle = this._lifecycle;
    this._store = store;
    this._invoke =
      options.invoke !== undefined
        ? options.invoke
        : process.env.IS_TAURI && window.__TAURI__?.core
          ? (cmd, payload) => window.__TAURI__.core.invoke(cmd, payload)
          : null;

    this.state.profile = profileScopeFromStore(store);
    if (
      this._invoke &&
      process.env.IS_ANDROID !== true &&
      this.currentPlatform === 'desktop'
    )
      this._osdTheme = startOsdTheme();

    if (store?.state?.data) {
      this._stops.push(
        watch(
          () => profileScopeFromStore(store),
          nextProfile => {
            if (nextProfile === this.state.profile) return;
            this.state.profile = nextProfile;
            this._clearAllThemeStyles();
            this.state.slotErrors = {};
            this.state.runtimeDiagnostics = {};
            this.state.packages = this.state.packages.filter(
              pkg => pkg.builtin
            );
            this._enqueueStop(this._runtimeProxy.stopAll());
            if (this._invoke) void this._syncFromNative();
            else this._syncFromWeb();
          }
        )
      );
    }

    if (this._invoke) {
      await this._syncFromNative();
      if (lifecycle !== this._lifecycle) return;
      const capabilities = await this._invoke('ext_runtime_stats').catch(
        () => null
      );
      if (lifecycle !== this._lifecycle) return;
      this.state.runtimeCapabilities = {
        available: capabilities?.available === true,
        backend: capabilities?.backend || null,
      };
      this._reconcileCapabilityAvailability();
      await this._invoke('ext_mark_healthy').catch(() => {});
      if (lifecycle !== this._lifecycle) return;
    } else {
      this._initWebStore();
      this._syncFromWeb();
    }
    this.state.ready = true;
    const player = store?.state?.player;
    if (player?.setNextPolicyResolver) {
      this._stops.push(
        watch(
          () => this._runtimeProxy.nextPolicyKey(),
          key => {
            const resolve = (request, isCurrent) =>
              this._runtimeProxy.proposeNext(request, isCurrent);
            player.setNextPolicyResolver(key ? resolve : null);
          },
          { immediate: true }
        ),
        () => player.setNextPolicyResolver(null)
      );
    }

    this._stops.push(
      watch(
        () => [
          this.currentPlatform,
          this.state.safeMode,
          this.state.selections.desktop['theme.tokens'],
          this.state.selections.desktop['client.interface'],
          this.state.slotErrors['desktop:client.interface'],
          this.state.selections.mobile['theme.tokens'],
          this.state.packages
            .map(p => `${p.id}:${p.enabled}:${p.generation}`)
            .join('|'),
          JSON.stringify(this.state.userTokenOverrides),
        ],
        () => this.applyGlobalThemeTokens(),
        { immediate: true }
      )
    );

    return () => {
      if (lifecycle === this._lifecycle) this.dispose();
    };
  }

  dispose() {
    for (const stop of this._stops) stop();
    this._stops = [];
    this._lifecycle++;
    this._nativeBlocks.clear();
    this._enqueueStop(this._runtimeProxy.stopAll());
    this.state.runtimeDiagnostics = {};
    this.state.packages = BUILTIN_PRESETS.map(p => clonePreset(p));
    this._clearAllThemeStyles();
    this._osdTheme?.dispose();
    this._osdTheme = null;
    this.state.slotErrors = {};
    this.state.ready = false;
    this.state.runtimeCapabilities = { available: false, backend: null };
  }

  _initWebStore() {
    const ws = readWebState();
    if (ws.bootPending) {
      const activeIds = Object.values(ws.packages)
        .filter(p => p.enabled)
        .map(p => p.id);
      if (activeIds.length > 0) {
        ws.safeMode = true;
        ws.quarantined = Array.from(new Set([...ws.quarantined, ...activeIds]));
      }
    }
    ws.bootPending = false;
    this._webStore = ws;
    writeWebState(ws);
  }

  _hydrateNativeSnapshot(snap) {
    const ws = readWebState();
    this.state.safeMode =
      this._nativeBlocks.has('safeMode') || Boolean(snap.safeMode);
    this.state.scriptsEnabled =
      !this._nativeBlocks.has('scriptsEnabled') &&
      snap.scriptsEnabled !== false;
    this.state.quarantined = Array.isArray(snap.quarantined)
      ? [...snap.quarantined]
      : [];
    this.state.selections.desktop = { ...(snap.selections?.desktop || {}) };
    this.state.selections.mobile = { ...(snap.selections?.mobile || {}) };
    const builtins = BUILTIN_PRESETS.map(p =>
      clonePreset(p, Boolean(ws.builtinEnabled?.[p.id]))
    );
    this._reconcileCapabilityAvailability([
      ...builtins,
      ...(snap.packages || []),
    ]);
  }

  _reconcileCapabilityAvailability(packages = this.state.packages) {
    const available = this.state.runtimeCapabilities.available;
    const resolved = packages.map(pkg => {
      if (pkg.builtin) return pkg;
      // Rust 的 HydratedPackage 直接携带清单字段。
      const capabilities = packageCapabilities(pkg, available);
      const requestedEnabled = pkg.requestedEnabled ?? pkg.enabled;
      const blocked =
        this._nativeBlocks.has('enabled:' + pkg.id) ||
        this._nativeBlocks.has(
          'permissions:' + this.state.profile + ':' + pkg.id
        );
      return {
        ...pkg,
        ...capabilities,
        requestedEnabled,
        enabled: Boolean(requestedEnabled) && !blocked && capabilities.runnable,
        builtin: false,
      };
    });
    this._replacePackages(resolved);
  }

  _replacePackages(packages) {
    for (const previous of this.state.packages) {
      if (!previous.entry?.worker) continue;
      const next = packages.find(pkg => pkg.id === previous.id);
      if (!next?.enabled || previous.generation !== next.generation)
        this._stopScript(previous.id);
    }
    this.state.packages = packages;
    this.applyGlobalThemeTokens();
  }

  _stopScript(pluginId) {
    // 安装、撤权与禁用命令自行终止 QuickJS，先等播放端撤销该插件的规则。
    this._enqueueStop(
      this._runtimeProxy.stopPlugin(pluginId, { notifyNative: false })
    );
  }

  _enqueueStop(stopped) {
    if (stopped)
      this._nativeQueue = Promise.all([this._nativeQueue, stopped]).catch(
        err => {
          this.state.lastError = String(err?.message || err);
        }
      );
  }

  // 原生写操作返回整份快照，串行提交，避免旧档案或较慢的响应覆盖新选择。
  _nativeChange(command, payload = {}, blockKey, close = false) {
    const profile = this.state.profile;
    const lifecycle = this._lifecycle;
    // 关闭立即生效。旧快照和失败响应都不能解除限制，只有对应写入确认才能解除。
    if (close) this._nativeBlocks.set(blockKey, payload);
    const block = this._nativeBlocks.get(blockKey);
    const current = () =>
      lifecycle === this._lifecycle && profile === this.state.profile;
    const request = this._nativeQueue.then(async () => {
      if (!current()) return this.state;
      const snap = await this._invoke(command, { ...payload, profile });
      if (block && this._nativeBlocks.get(blockKey) === block)
        this._nativeBlocks.delete(blockKey);
      if (current()) {
        this._hydrateNativeSnapshot(snap);
        this.state.lastError = null;
        // 共用脚本在最后一个槽位被替换时释放，下一次选择需等待原生回收。
        await this._runtimeProxy.stopUnused();
      }
      return this.state;
    });
    this._nativeQueue = request.catch(err => {
      if (current()) this.state.lastError = String(err?.message || err);
    });
    return request;
  }

  async _syncFromNative() {
    await this._nativeChange('ext_get_state').catch(() => {});
  }

  _syncFromWeb() {
    const ws = this._webStore || readWebState();
    this._webStore = ws;
    const profile = this.state.profile;
    this.state.safeMode = Boolean(ws.safeMode);
    this.state.scriptsEnabled = ws.scriptsEnabled !== false;
    this.state.quarantined = [...(ws.quarantined || [])];
    this.state.selections.desktop = { ...(ws.selections?.desktop || {}) };
    this.state.selections.mobile = { ...(ws.selections?.mobile || {}) };
    const builtins = BUILTIN_PRESETS.map(p =>
      clonePreset(p, Boolean(ws.builtinEnabled?.[p.id]))
    );
    const externals = Object.values(ws.packages || {}).map(rec => {
      const { granted, revoked } = permissionGrant(
        rec,
        ws.permissions?.[profile]?.[rec.id],
        this.state.runtimeCapabilities.available
      );
      const missing = (rec.manifest.permissions || []).some(
        p => !granted.includes(p)
      );
      const capabilities = packageCapabilities(
        rec.manifest,
        this.state.runtimeCapabilities.available
      );
      const cfg = ws.configs?.[profile]?.[rec.id] || {
        schemaVersion: rec.manifest.config?.schemaVersion || 1,
        values: { ...(rec.manifest.config?.defaults || {}) },
      };
      const quarantined = this.state.quarantined.includes(rec.id);
      return {
        id: rec.id,
        name: rec.manifest.name,
        manifestVersion: rec.manifest.manifestVersion,
        themeEngine:
          rec.manifest.manifestVersion >= 2
            ? rec.manifest.themeEngine
            : undefined,
        version: rec.version,
        publisher: rec.manifest.publisher || '',
        description: rec.manifest.description || '',
        license: rec.manifest.license || '',
        sha256: rec.sha256,
        targets: rec.manifest.targets,
        entry: rec.manifest.entry || null,
        assets: rec.manifest.assets,
        contributes: rec.manifest.contributes,
        permissions: rec.manifest.permissions || [],
        optionalPermissions: rec.manifest.optionalPermissions || [],
        grantedPermissions: granted,
        revokedPermissions: revoked,
        ...capabilities,
        enabled:
          Boolean(rec.enabled) &&
          !quarantined &&
          !missing &&
          capabilities.runnable,
        generation: rec.generation || 1,
        pendingPermissionReview: missing,
        quarantined,
        source: rec.source || 'local-file',
        builtin: false,
        views: rec.views || {},
        themes: rec.themes || {},
        scripts: rec.scripts || {},
        config: cfg,
      };
    });
    this._replacePackages([...builtins, ...externals]);
  }

  getPlugin(pluginId) {
    return this.state.packages.find(p => p.id === pluginId) || null;
  }

  _target(platform) {
    if (!this._invoke) return 'web';
    return platform === 'mobile' ? 'android' : 'windows';
  }

  _slotAvailable(platform, slotId) {
    return capabilityAvailable(
      'slots',
      slotId,
      slotId === 'policy.next' ? this._target(platform) : platform,
      this.state.runtimeCapabilities.available
    );
  }

  supportsTheme(pkg, platform) {
    return (
      this._supportsTarget(pkg, platform) &&
      pkg.contributes.some(
        c =>
          c.slot === 'theme.tokens' &&
          (!c.platform || c.platform === platform) &&
          (c.scope || 'global') === 'global'
      )
    );
  }

  getSlotCandidates(platform, slotId) {
    if (!this._slotAvailable(platform, slotId)) return [];
    return this.state.packages.filter(
      pkg =>
        pkg.runnable !== false &&
        this._supportsTarget(pkg, platform) &&
        pkg.contributes.some(
          c =>
            c.slot === slotId &&
            (!c.platform || c.platform === platform) &&
            (slotId !== 'theme.tokens' || (c.scope || 'global') === 'global')
        )
    );
  }

  getSelectedPluginId(platform, slotId) {
    return this.state.selections[platform]?.[slotId] || BUILTIN_DEFAULT_ID;
  }

  _supportsTarget(pkg, platform) {
    return pkg.targets?.includes(this._target(platform)) ?? false;
  }

  resolveSlot(platform, slotId) {
    if (this.state.safeMode) {
      return { mode: 'builtin', reason: 'safe-mode' };
    }
    if (!this._slotAvailable(platform, slotId))
      return { mode: 'builtin', reason: 'unsupported' };
    const selectedId = this.getSelectedPluginId(platform, slotId);
    if (!selectedId || selectedId === BUILTIN_DEFAULT_ID) {
      return { mode: 'builtin', reason: 'default' };
    }
    const errorKey = `${platform}:${slotId}`;
    const errRec = this.state.slotErrors[errorKey];
    if (errRec && errRec.pluginId === selectedId) {
      return {
        mode: 'builtin',
        reason: 'runtime-error',
        error: errRec.message,
      };
    }
    const pkg = this.getPlugin(selectedId);
    if (!pkg || !pkg.enabled || pkg.quarantined) {
      return { mode: 'builtin', reason: 'disabled' };
    }
    if (pkg.runnable === false) {
      return {
        mode: 'builtin',
        reason: 'unsupported-capability',
        unsupportedCapabilities: pkg.unsupportedCapabilities || [],
      };
    }
    if (!this._supportsTarget(pkg, platform)) {
      return { mode: 'builtin', reason: 'unsupported-target' };
    }
    const contrib =
      pkg.contributes.find(c => c.slot === slotId && c.platform === platform) ||
      pkg.contributes.find(c => c.slot === slotId && !c.platform);
    if (!contrib) return { mode: 'builtin', reason: 'no-contribution' };

    const view = contrib.view ? pkg.views?.[contrib.view] : null;
    if (slotId.startsWith('client.')) {
      if (!pkg.grantedPermissions.includes('ui.layout.replace'))
        return { mode: 'builtin', reason: 'permission' };
      try {
        validateClientLayout(slotId, view, pkg);
      } catch {
        return { mode: 'builtin', reason: 'invalid-layout' };
      }
    }
    if (slotId !== 'theme.tokens' && slotId !== 'policy.next' && !view) {
      return { mode: 'builtin', reason: 'missing-view' };
    }

    // 合并局部主题变量（Precedence: 全局主题 -> 页面局部变量 -> 用户显式覆盖）
    const localTokens = {};
    for (const tc of pkg.contributes) {
      if (
        tc.slot === 'theme.tokens' &&
        (!tc.platform || tc.platform === platform) &&
        tc.scope === slotId &&
        tc.tokens
      ) {
        Object.assign(localTokens, pkg.themes?.[tc.tokens] || {});
      }
    }
    Object.assign(localTokens, this.state.userTokenOverrides[slotId] || {});

    return {
      mode: 'plugin',
      plugin: pkg,
      contribution: contrib,
      view,
      localTokens,
      instanceKey: `${pkg.id}@${pkg.version}#${pkg.generation}:${platform}:${slotId}`,
    };
  }

  hasCustomPlayerPage(platform = this.currentPlatform) {
    return this.resolveSlot(platform, 'player.page').mode === 'plugin';
  }

  hasCustomPlayerBar(platform = this.currentPlatform) {
    return this.resolveSlot(platform, 'player.bar').mode === 'plugin';
  }

  reportSlotFailure(platform, slotId, pluginId, error) {
    const key = `${platform}:${slotId}`;
    this.state.slotErrors[key] = {
      pluginId,
      message: String(error?.message || error || '声明式视图渲染异常'),
      at: Date.now(),
    };
    this._enqueueStop(this._runtimeProxy.stopUnused());
  }

  clearSlotFailure(platform, slotId) {
    delete this.state.slotErrors[`${platform}:${slotId}`];
  }

  // ── 作用域主题变量引擎（桌面与移动互不串扰，卸载归零） ──

  _clearAllThemeStyles() {
    for (const scope of this._assetScopes.values()) scope.dispose?.();
    this._assetScopes.clear();
    for (const el of this._styleElements.values()) {
      el.remove();
    }
    this._styleElements.clear();
  }

  _themeTokens(pkg, platform) {
    const tokens = {};
    for (const c of pkg.contributes) {
      if (
        c.slot !== 'theme.tokens' ||
        (c.platform && c.platform !== platform) ||
        (c.scope || 'global') !== 'global'
      )
        continue;
      const file = pkg.themes?.[c.tokens];
      if (!file) throw new Error('主题文件丢失或已损坏');
      Object.assign(tokens, file);
    }
    return tokens;
  }

  async _updateThemeAssets(platform, pkg) {
    const previous = this._assetScopes.get(platform);
    const profile = this.state.profile;
    const key =
      pkg?.assets && platform === this.currentPlatform
        ? [profile, pkg.id, pkg.generation, pkg.sha256].join(':')
        : undefined;
    if (previous?.key === key) return;
    previous?.dispose?.();
    this._assetScopes.delete(platform);
    if (!key) return;
    const scope = { key };
    this._assetScopes.set(platform, scope);
    try {
      const packed = this._invoke
        ? await this._invoke('ext_read_theme_assets', {
            pluginId: pkg.id,
            profile,
          })
        : this._webStore.packages[pkg.id].assetData;
      // 旧账号或旧版本的资源可能晚于下一次切换完成。
      if (this._assetScopes.get(platform) !== scope) return;
      scope.dispose = mountThemeAssets(
        themeRoot(platform),
        platform,
        pkg.assets,
        packed
      );
    } catch (error) {
      if (this._assetScopes.get(platform) !== scope) return;
      this._assetScopes.delete(platform);
      this.state.lastError =
        '主题资源加载失败：' + String(error?.message || error);
    }
  }

  _applyPlatformTheme(platform) {
    if (typeof document === 'undefined') return;
    const selectedId = this.getSelectedPluginId(platform, 'theme.tokens');
    const pkg = this.getPlugin(selectedId);
    let css = '';
    let tokens = {};
    let active = null;
    try {
      if (
        !this.state.safeMode &&
        pkg?.enabled &&
        pkg.runnable !== false &&
        !pkg.quarantined &&
        this.supportsTheme(pkg, platform)
      ) {
        tokens = this._themeTokens(pkg, platform);
        Object.assign(tokens, this.state.userTokenOverrides.global || {});
        css = compileClientTheme(platform, tokens);
        if (pkg.manifestVersion >= 2) {
          const { layout, material } = validateThemeV2(pkg.themeEngine);
          const root = themeRoot(platform);
          if (layout && pkg.grantedPermissions.includes('ui.layout.replace'))
            css += compileLayoutV2(root, layout, platform === 'mobile');
          if (material)
            css += compileMaterial(
              root,
              material,
              this.state.glassQuality,
              platform
            );
        }
        active = pkg;
      }
      this.clearSlotFailure(platform, 'theme.tokens');
    } catch (error) {
      tokens = {};
      css = '';
      this.reportSlotFailure(platform, 'theme.tokens', selectedId, error);
    }
    void this._updateThemeAssets(platform, active);
    if (platform === 'desktop') {
      const view = active && this.activeInterface?.view;
      if (view?.rules) css += compileSurface(view, ' #app[data-theme-surface]');
      this._osdTheme?.update(tokens, view?.osd);
    }
    let el = this._styleElements.get(platform);
    if (!css) {
      el?.remove();
      this._styleElements.delete(platform);
      return;
    }
    if (!el) {
      el = document.createElement('style');
      el.setAttribute('data-ypm-ext-theme', platform);
      document.head.appendChild(el);
      this._styleElements.set(platform, el);
    }
    if (el.textContent !== css) el.textContent = css;
  }

  applyGlobalThemeTokens() {
    this._applyPlatformTheme('desktop');
    this._applyPlatformTheme('mobile');
  }

  // ── 安装 / 预览 / 启停 / 权限 / 槽位 / 安全模式操作 ──

  async pickAndPreviewNative() {
    if (!this._invoke) return null;
    const preview = await this._invoke('ext_pick_and_preview', {
      profile: this.state.profile,
    });
    if (!preview) return null;
    const capabilityIssues = manifestCapabilityIssues(
      preview.manifest,
      this.state.runtimeCapabilities.available
    );
    return {
      ...preview,
      capabilityIssues,
      unsupportedOptionalPermissions: capabilityIssues.optionalPermissions,
    };
  }

  async previewArchiveBytes(pathLabel, bytes) {
    const validated = await validatePluginArchive(bytes);
    const capabilityIssues = manifestCapabilityIssues(
      validated.manifest,
      this.state.runtimeCapabilities.available
    );
    const prev = this.getPlugin(validated.manifest.id);
    const granted = new Set(prev?.grantedPermissions || []);
    const revoked = new Set(prev?.revokedPermissions || []);
    const publisherChanged =
      Boolean(prev) && prev.publisher !== (validated.manifest.publisher || '');
    const addedPermissions = (validated.manifest.permissions || []).filter(
      p => publisherChanged || !granted.has(p)
    );
    const previouslyRevoked = [
      ...(validated.manifest.permissions || []),
      ...(validated.manifest.optionalPermissions || []),
    ].filter(p => revoked.has(p));
    return {
      path: pathLabel,
      bytes,
      sha256: validated.sha256,
      manifest: validated.manifest,
      isUpdate: Boolean(prev),
      previousVersion: prev?.version || null,
      addedPermissions,
      previouslyRevoked,
      unsupportedOptionalPermissions: capabilityIssues.optionalPermissions,
      capabilityIssues,
      requiresReconfirm:
        Boolean(prev) &&
        (publisherChanged ||
          addedPermissions.length > 0 ||
          previouslyRevoked.length > 0),
    };
  }

  async installPackage({
    path,
    pluginId = null,
    expectedSha256,
    bytes,
    grantedPermissions = [],
  }) {
    if (this._invoke && path) {
      const previous = pluginId ? this.getPlugin(pluginId) : null;
      if (previous?.entry?.worker) {
        previous.enabled = false;
        this._stopScript(pluginId);
      }
      try {
        return await this._nativeChange('ext_install_package', {
          path,
          pluginId,
          expectedSha256,
          grantedPermissions,
        });
      } catch (err) {
        await this._syncFromNative();
        throw err;
      }
    }
    const profile = this.state.profile;
    const validated = await validatePluginArchive(bytes);
    if (expectedSha256 && validated.sha256 !== expectedSha256)
      throw new Error('STALE_PREVIEW: 文件内容已变化，请重新导入');
    const capabilities = packageCapabilities(
      validated.manifest,
      this.state.runtimeCapabilities.available
    );
    if (!capabilities.runnable) {
      throw new Error('UNSUPPORTED_CAPABILITY: 插件必需能力当前不可用');
    }
    if (profile !== this.state.profile) throw new Error('STALE_INSTANCE');
    const previous = this._webStore || readWebState();
    const ws = {
      ...previous,
      packages: { ...previous.packages },
      permissions: {
        ...previous.permissions,
        [profile]: { ...previous.permissions[profile] },
      },
      configs: {
        ...previous.configs,
        [profile]: { ...previous.configs[profile] },
      },
    };
    const id = validated.manifest.id;
    const prev = ws.packages[id];
    const existingGrant = ws.permissions?.[profile]?.[id];
    const prevRevoked = new Set(existingGrant?.revoked || []);
    const effectiveGranted = filterSupportedPermissions(
      validated.manifest,
      grantedPermissions,
      this.state.runtimeCapabilities.available
    );
    const grantedSet = new Set(effectiveGranted);
    const missingRequired = (validated.manifest.permissions || []).filter(
      p => !grantedSet.has(p)
    );

    if (prev) {
      const oldCfg = ws.configs?.[profile]?.[id] || {
        schemaVersion: prev.manifest.config?.schemaVersion || 1,
        values: { ...(prev.manifest.config?.defaults || {}) },
      };
      // 在配置副本上迁移，失败直接抛错且不污染原配置与旧包
      const nextCfg = migrateConfigCopy(
        oldCfg.schemaVersion,
        oldCfg.values,
        validated.manifest.config
      );
      const publisherChanged =
        (prev.manifest.publisher || '') !==
        (validated.manifest.publisher || '');
      const expandedRequired = (validated.manifest.permissions || []).some(
        p => publisherChanged || !(existingGrant?.granted || []).includes(p)
      );
      const pendingReview =
        missingRequired.length > 0 ||
        (expandedRequired && grantedPermissions.length === 0);

      ws.configs[profile][id] = nextCfg;
      ws.packages[id] = {
        id,
        version: validated.manifest.version,
        sha256: validated.sha256,
        manifest: validated.manifest,
        views: validated.views,
        themes: validated.themes,
        assetData: validated.assetData,
        scripts: validated.scripts || {},
        enabled: Boolean(prev.enabled) && !pendingReview,
        generation: (prev.generation || 1) + 1,
        pendingPermissionReview: pendingReview,
        source: 'local-file',
      };
      for (const g of effectiveGranted) prevRevoked.delete(g);
      if (grantedPermissions.length > 0 || !existingGrant) {
        ws.permissions[profile][id] = {
          publisher: validated.manifest.publisher || '',
          granted: effectiveGranted,
          revoked: Array.from(prevRevoked),
        };
      }
    } else {
      // 首装默认禁用，绝不抢占槽位
      ws.packages[id] = {
        id,
        version: validated.manifest.version,
        sha256: validated.sha256,
        manifest: validated.manifest,
        views: validated.views,
        themes: validated.themes,
        assetData: validated.assetData,
        scripts: validated.scripts || {},
        enabled: false,
        generation: 1,
        pendingPermissionReview: missingRequired.length > 0,
        source: 'local-file',
      };
      ws.configs[profile][id] = {
        schemaVersion: validated.manifest.config?.schemaVersion || 1,
        values: { ...(validated.manifest.config?.defaults || {}) },
      };
      ws.permissions[profile][id] = {
        publisher: validated.manifest.publisher || '',
        granted: effectiveGranted,
        revoked: Array.from(prevRevoked),
      };
    }

    localStorage.setItem(STORAGE_KEY, JSON.stringify(ws));
    this._webStore = ws;
    this._syncFromWeb();
    return this.state;
  }

  async applyTheme(platform, pluginId) {
    if (this.state.safeMode) throw new Error('请先退出安全模式');
    const pkg = this.getPlugin(pluginId);
    if (
      !['desktop', 'mobile'].includes(platform) ||
      !pkg ||
      pkg.quarantined ||
      pkg.runnable === false ||
      !this.supportsTheme(pkg, platform)
    ) {
      throw new Error('该主题在当前平台不可用');
    }
    if (
      pkg.permissions.some(
        id =>
          !pkg.grantedPermissions.includes(id) ||
          pkg.revokedPermissions.includes(id)
      )
    ) {
      throw new Error('请先在管理权限中确认主题所需权限');
    }
    compileClientTheme(platform, this._themeTokens(pkg, platform));
    const slots = new Set(['theme.tokens']);
    for (const c of pkg.contributes) {
      if (
        !(c.slot.startsWith('player.') || c.slot.startsWith('client.')) ||
        (c.platform && c.platform !== platform) ||
        !this._slotAvailable(platform, c.slot)
      )
        continue;
      if (!pkg.views?.[c.view]) throw new Error('主题布局文件丢失，请重新安装');
      slots.add(c.slot);
    }
    if (this._invoke) {
      const enablePreset = pkg.builtin && !pkg.enabled;
      if (enablePreset) await this.setEnabled(pluginId, true);
      try {
        await this._nativeChange(
          'ext_set_enabled',
          { pluginId, enabled: true, themePlatform: platform },
          'enabled:' + pluginId
        );
      } catch (error) {
        if (enablePreset) await this.setEnabled(pluginId, false);
        throw error;
      }
    } else {
      // 先写入副本，存储配额不足时保留之前的外观和权限。
      const ws = { ...(this._webStore || readWebState()) };
      if (pkg.builtin) {
        ws.builtinEnabled = { ...ws.builtinEnabled, [pluginId]: true };
      } else {
        const record = ws.packages[pluginId];
        ws.packages = {
          ...ws.packages,
          [pluginId]: {
            ...record,
            enabled: true,
            pendingPermissionReview: false,
            generation: (record.generation || 1) + 1,
          },
        };
      }
      const selections = { ...ws.selections[platform] };
      for (const key of Object.keys(selections)) {
        if (key.startsWith('player.') || key.startsWith('client.'))
          delete selections[key];
      }
      for (const slot of slots) selections[slot] = pluginId;
      ws.selections = { ...ws.selections, [platform]: selections };
      localStorage.setItem(STORAGE_KEY, JSON.stringify(ws));
      this._webStore = ws;
      this._syncFromWeb();
    }
    for (const slot of slots) this.clearSlotFailure(platform, slot);
    return this.state;
  }

  async setEnabled(pluginId, enabled, grantedPermissions = null) {
    const pkg = this.getPlugin(pluginId);
    if (!pkg) throw new Error('INVALID_ARGUMENT: 插件不存在');
    if (enabled && pkg.runnable === false) {
      throw new Error(
        'UNSUPPORTED_CAPABILITY: 插件声明了当前宿主无法运行的权限或槽位'
      );
    }
    if (pkg.builtin) {
      const prev = this._webStore || readWebState();
      const ws = {
        ...prev,
        builtinEnabled: {
          ...prev.builtinEnabled,
          [pluginId]: Boolean(enabled),
        },
      };
      localStorage.setItem(STORAGE_KEY, JSON.stringify(ws));
      this._webStore = ws;
      pkg.enabled = Boolean(enabled);
      pkg.generation += 1;
      if (enabled) this._clearErrorsForPlugin(pluginId);
      this.applyGlobalThemeTokens();
      return this.state;
    }
    if (this._invoke) {
      if (!enabled) {
        pkg.enabled = false;
        this._stopScript(pluginId);
      }
      const state = await this._nativeChange(
        'ext_set_enabled',
        { pluginId, enabled, grantedPermissions },
        'enabled:' + pluginId,
        !enabled
      );
      if (enabled) this._clearErrorsForPlugin(pluginId);
      return state;
    }
    const ws = this._webStore || readWebState();
    const profile = this.state.profile;
    const rec = ws.packages[pluginId];
    if (!rec) throw new Error('INVALID_ARGUMENT: 插件不存在');
    ws.permissions[profile] ||= {};
    const grant = permissionGrant(
      rec,
      ws.permissions[profile][pluginId],
      this.state.runtimeCapabilities.available
    );
    const grantedSet = new Set(grant.granted);
    const revokedSet = new Set(grant.revoked);
    if (Array.isArray(grantedPermissions)) {
      for (const p of filterSupportedPermissions(
        rec.manifest,
        grantedPermissions,
        this.state.runtimeCapabilities.available
      )) {
        grantedSet.add(p);
        revokedSet.delete(p);
      }
    }
    if (enabled) {
      const missing = (rec.manifest.permissions || []).some(
        p => !grantedSet.has(p) || revokedSet.has(p)
      );
      if (missing) {
        throw new Error(
          'PLUGIN_DENIED: 缺少或已撤销必需权限，请先重新确认授权'
        );
      }
      ws.quarantined = (ws.quarantined || []).filter(q => q !== pluginId);
      rec.pendingPermissionReview = false;
      this._clearErrorsForPlugin(pluginId);
    }
    grant.granted = Array.from(grantedSet);
    grant.revoked = Array.from(revokedSet);
    ws.permissions[profile][pluginId] = grant;
    rec.enabled = Boolean(enabled);
    rec.generation = (rec.generation || 1) + 1;
    writeWebState(ws);
    this._webStore = ws;
    this._syncFromWeb();
    return this.state;
  }

  async updatePermissions(pluginId, granted = [], revoked = []) {
    if (this._invoke) {
      const pkg = this.getPlugin(pluginId);
      if (pkg) pkg.enabled = false;
      this._stopScript(pluginId);
      return this._nativeChange(
        'ext_update_permissions',
        { pluginId, granted, revoked },
        'permissions:' + this.state.profile + ':' + pluginId,
        true
      );
    }
    const ws = this._webStore || readWebState();
    const profile = this.state.profile;
    const rec = ws.packages[pluginId];
    if (!rec) throw new Error('INVALID_ARGUMENT: 插件不存在');
    ws.permissions[profile] ||= {};
    const grant = permissionGrant(
      rec,
      ws.permissions[profile][pluginId],
      this.state.runtimeCapabilities.available
    );
    const gSet = new Set(grant.granted);
    const rSet = new Set(grant.revoked);
    for (const p of filterSupportedPermissions(
      rec.manifest,
      granted,
      this.state.runtimeCapabilities.available
    )) {
      gSet.add(p);
      rSet.delete(p);
    }
    for (const p of revoked) {
      gSet.delete(p);
      rSet.add(p);
    }
    grant.granted = Array.from(gSet);
    grant.revoked = Array.from(rSet);
    ws.permissions[profile][pluginId] = grant;
    const missingRequired = (rec.manifest.permissions || []).some(
      p => !gSet.has(p) || rSet.has(p)
    );
    rec.generation++;
    rec.pendingPermissionReview = missingRequired;
    if (missingRequired) rec.enabled = false;
    writeWebState(ws);
    this._webStore = ws;
    this._syncFromWeb();
    return this.state;
  }

  async selectSlot(platform, slotId, pluginId) {
    if (!this._slotAvailable(platform, slotId)) {
      throw new Error('UNSUPPORTED_CAPABILITY: 当前宿主无法运行此槽位');
    }
    const value =
      !pluginId || pluginId === BUILTIN_DEFAULT_ID ? null : pluginId;
    this.clearSlotFailure(platform, slotId);
    if (this._invoke)
      return this._nativeChange('ext_select_slot', {
        platform,
        slot: slotId,
        pluginId: value,
      });
    const ws = this._webStore || readWebState();
    ws.selections[platform] ||= {};
    if (value) ws.selections[platform][slotId] = value;
    else delete ws.selections[platform][slotId];
    writeWebState(ws);
    this._webStore = ws;
    this._syncFromWeb();
    return this.state;
  }

  async setSafeMode(enabled) {
    if (enabled) this.state.safeMode = true;
    if (enabled) this._enqueueStop(this._runtimeProxy.stopAll(false));
    if (this._invoke)
      return this._nativeChange(
        'ext_set_safe_mode',
        { enabled: Boolean(enabled) },
        'safeMode',
        enabled
      );
    const ws = this._webStore || readWebState();
    ws.safeMode = Boolean(enabled);
    ws.bootPending = false;
    writeWebState(ws);
    this._webStore = ws;
    this._syncFromWeb();
    return this.state;
  }

  async setScriptsEnabled(enabled) {
    if (enabled && !this.state.runtimeCapabilities.available)
      throw new Error('UNSUPPORTED');
    if (!enabled) {
      this.state.scriptsEnabled = false;
      this._enqueueStop(this._runtimeProxy.stopAll(false));
    }
    if (this._invoke)
      return this._nativeChange(
        'ext_set_scripts_enabled',
        { enabled: Boolean(enabled) },
        'scriptsEnabled',
        !enabled
      );
    const ws = this._webStore || readWebState();
    ws.scriptsEnabled = Boolean(enabled);
    writeWebState(ws);
    this._webStore = ws;
    this._syncFromWeb();
    return this.state;
  }

  async restoreDefaults(platform = null) {
    this.state.slotErrors = {};
    if (this._invoke)
      return this._nativeChange('ext_restore_defaults', { platform });
    const ws = this._webStore || readWebState();
    if (platform === 'desktop') ws.selections.desktop = {};
    else if (platform === 'mobile') ws.selections.mobile = {};
    else ws.selections = { desktop: {}, mobile: {} };
    writeWebState(ws);
    this._webStore = ws;
    this._syncFromWeb();
    return this.state;
  }

  async uninstallPackage(pluginId, removeConfig = false) {
    const key = preferenceKey(this.state.profile, pluginId);
    const clearPreferences = () => {
      if (!removeConfig) return;
      try {
        localStorage.removeItem(key);
      } catch {
        // 存储不可用时不阻止卸载。
      }
    };
    const pkg = this.getPlugin(pluginId);
    if (pkg) pkg.enabled = false;
    this._stopScript(pluginId);
    this._clearErrorsForPlugin(pluginId);
    delete this.state.runtimeDiagnostics[pluginId];
    if (this._invoke) {
      const state = await this._nativeChange(
        'ext_uninstall_package',
        { pluginId, removeConfig: Boolean(removeConfig) },
        'enabled:' + pluginId,
        true
      );
      clearPreferences();
      return state;
    }
    const ws = this._webStore || readWebState();
    delete ws.packages[pluginId];
    ws.quarantined = (ws.quarantined || []).filter(q => q !== pluginId);
    for (const plat of ['desktop', 'mobile']) {
      for (const [slot, chosen] of Object.entries(ws.selections[plat] || {})) {
        if (chosen === pluginId) delete ws.selections[plat][slot];
      }
    }
    if (removeConfig && ws.configs?.[this.state.profile]) {
      delete ws.configs[this.state.profile][pluginId];
    }
    writeWebState(ws);
    this._webStore = ws;
    this._syncFromWeb();
    clearPreferences();
    return this.state;
  }

  _clearErrorsForPlugin(pluginId) {
    for (const [k, v] of Object.entries(this.state.slotErrors)) {
      if (v.pluginId === pluginId) delete this.state.slotErrors[k];
    }
  }
}

export const extensionManager = new ExtensionManager();

export function startExtensions(store, options) {
  return extensionManager.init(store, options);
}
