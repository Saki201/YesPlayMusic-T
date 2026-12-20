import CONTRACT from '../../contracts/plugins/v1.json';
import HOST_CAPABILITIES from '../../contracts/plugins/host-capabilities.v1.json';
import { assetEntries, encodeThemeAssets } from './themeAssets';

export const PLUGIN_CONTRACT = Object.freeze(CONTRACT);
export const HOST_SDK_VERSION = CONTRACT.hostSdkVersion;
export const PLUGIN_CAPABILITIES = Object.freeze(HOST_CAPABILITIES);

function isPlayerViewSlot(slot) {
  return CONTRACT.slots[slot]?.requiredPermission === 'ui.player.replace';
}

export const SCRIPT_SLOTS = Object.freeze(
  Object.keys(CONTRACT.slots).filter(
    slot => slot === 'policy.next' || isPlayerViewSlot(slot)
  )
);

const ALLOWED_TARGETS = new Set(CONTRACT.targets);
const ALLOWED_PERMISSIONS = new Set(CONTRACT.permissions);
const ALLOWED_NODE_TYPES = new Set(CONTRACT.nodeTypes);
const COLOR_TOKENS = new Set(CONTRACT.themeTokens.color);
const LENGTH_TOKENS = new Set(CONTRACT.themeTokens.length);
const NUMBER_TOKENS = new Set(CONTRACT.themeTokens.number);
const LIMITS = CONTRACT.limits;

const ID_RE = /^[a-z][a-z0-9-]*(\.[a-z][a-z0-9-]*){1,5}$/;
const SEMVER_RE =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;
const HEX_RE =
  /^#([0-9a-fA-F]{3}|[0-9a-fA-F]{4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/;
const COLOR_FN_RE = /^(rgb|rgba|hsl|hsla)\([0-9,\s.%/-]+\)$/;
const LENGTH_RE = /^(0|(\d+(?:\.\d+)?)(px|rem|em|%))$/;

export const PERMISSION_META = Object.freeze({
  'ui.layout.replace': {
    label: '重排桌面页面与导航',
    desc: '通过内置组件编排首页、导航、歌单、专辑、搜索、音乐库和设置页',
    risk: 'medium',
  },
  'ui.player.replace': {
    label: '替换播放界面',
    desc: '允许接管全屏播放页、底部播放栏或核心子区域',
    risk: 'medium',
  },
  'ui.contribute': {
    label: '扩展主题与外观',
    desc: '允许提供受校验的主题配色变量与局部视觉组件',
    risk: 'low',
  },
  'playback.read': {
    label: '读取播放状态',
    desc: '仅读取当前曲目公开元数据、进度、音量与能力快照',
    risk: 'low',
  },
  'lyrics.read': {
    label: '读取歌词文档',
    desc: '允许视图显示当前歌词，脚本可分页读取歌词、翻译、音译及逐字时间',
    risk: 'low',
  },
  'queue.read': {
    label: '读取播放队列',
    desc: '允许视图显示队列摘要，脚本可分页读取播放队列和插播条目',
    risk: 'low',
  },
  'playback.control': {
    label: '控制播放行为',
    desc: '允许触发播放/暂停、切歌、喜欢、循环与随机模式',
    risk: 'medium',
  },
  'playback.seek': {
    label: '定位播放进度',
    desc: '允许拖动或跳转到当前曲目指定毫秒位置',
    risk: 'medium',
  },
  'playback.rangeLoop': {
    label: '设置区间循环',
    desc: '允许为当前曲目绑定 A-B 区间循环规则',
    risk: 'medium',
  },
  'queue.write': {
    label: '编辑播放队列',
    desc: '允许按队列版本重排或增删队列条目',
    risk: 'high',
  },
  'policy.next': {
    label: '提供选曲策略',
    desc: '允许在宿主合法候选集中建议下一首曲目',
    risk: 'medium',
  },
  'storage.own': {
    label: '保存插件私有配置',
    desc: '仅在当前插件独立命名空间与配额内读写配置',
    risk: 'low',
  },
  'visualization.read': {
    label: '读取音频频谱',
    desc: '读取宿主降采样后的只读频谱包络数据',
    risk: 'low',
  },
  'network.fetch': {
    label: '受控网络请求',
    desc: '按授权域名发起受限网络请求（禁止回环与宿主凭据）',
    risk: 'high',
  },
  'files.selected': {
    label: '读取用户选定文件',
    desc: '仅访问用户显式选取的资源句柄',
    risk: 'high',
  },
});

export function capabilityStatus(kind, id, runtimeAvailable = false) {
  const capability = PLUGIN_CAPABILITIES[kind]?.[id];
  if (!capability) return { status: 'unsupported', surfaces: [] };
  if (capability.status === 'runtime-gated' && !runtimeAvailable) {
    return { ...capability, status: 'unavailable' };
  }
  return capability;
}

export function capabilityAvailable(
  kind,
  id,
  platform,
  runtimeAvailable = false
) {
  const capability = capabilityStatus(kind, id, runtimeAvailable);
  return (
    capability.status !== 'unsupported' &&
    capability.status !== 'planned' &&
    capability.status !== 'unavailable' &&
    capability.surfaces.includes(platform)
  );
}

export function capabilitySupportsManifest(
  kind,
  id,
  manifest,
  runtimeAvailable = false
) {
  const capability = capabilityStatus(kind, id, runtimeAvailable);
  if (['unsupported', 'planned', 'unavailable'].includes(capability.status)) {
    return false;
  }
  const hasDeclarativeView = (manifest?.contributes || []).some(
    contribution =>
      isPlayerViewSlot(contribution?.slot) &&
      typeof contribution.view === 'string'
  );
  const hasThemeTokens = (manifest?.contributes || []).some(
    contribution => contribution?.slot === 'theme.tokens'
  );
  const hasScript = typeof manifest?.entry?.worker === 'string';
  return (
    (capability.surfaces.includes('client-layout') &&
      manifest?.contributes?.some(c =>
        Object.hasOwn(CONTRACT.clientRegions, c.slot)
      )) ||
    (hasDeclarativeView && capability.surfaces.includes('declarative-view')) ||
    (hasThemeTokens && capability.surfaces.includes('theme-tokens')) ||
    (hasScript && capability.surfaces.includes('script'))
  );
}

export function capabilityImplemented(kind, id) {
  const status = PLUGIN_CAPABILITIES[kind]?.[id]?.status;
  return (
    status === 'implemented' ||
    status === 'partial' ||
    status === 'runtime-gated'
  );
}

function matchesTarget(targets, { slot, platform }) {
  const surfaces = PLUGIN_CAPABILITIES.slots[slot].surfaces;
  return targets.some(target =>
    PLUGIN_CAPABILITIES.targetPlatforms[target]?.some(
      layout =>
        (platform == null || platform === layout) &&
        surfaces.includes(slot === 'policy.next' ? target : layout)
    )
  );
}

export function manifestCapabilityIssues(manifest, runtimeAvailable = false) {
  return {
    requiredPermissions: (manifest?.permissions || []).filter(
      permission =>
        !capabilitySupportsManifest(
          'permissions',
          permission,
          manifest,
          runtimeAvailable
        )
    ),
    unsupportedSlots: (manifest?.contributes || [])
      .filter(
        contribution =>
          !capabilityImplemented('slots', contribution.slot) ||
          !matchesTarget(manifest.targets, contribution)
      )
      .map(contribution => contribution.slot),
    optionalPermissions: (manifest?.optionalPermissions || []).filter(
      permission =>
        !capabilitySupportsManifest(
          'permissions',
          permission,
          manifest,
          runtimeAvailable
        )
    ),
    unavailableSlots: (manifest?.contributes || [])
      .map(contribution => contribution.slot)
      .filter(
        slot =>
          capabilityStatus('slots', slot, runtimeAvailable).status ===
          'unavailable'
      ),
  };
}

export function filterSupportedPermissions(
  manifest,
  requestedPermissions,
  runtimeAvailable = false
) {
  const declared = new Set([
    ...(manifest?.permissions || []),
    ...(manifest?.optionalPermissions || []),
  ]);
  return requestedPermissions.filter(
    permission =>
      declared.has(permission) &&
      capabilitySupportsManifest(
        'permissions',
        permission,
        manifest,
        runtimeAvailable
      )
  );
}

export function getHostCapabilities(runtimeAvailable = false) {
  return {
    embeddedSlots: PLUGIN_CAPABILITIES.embeddedSlots,
    targetPlatforms: PLUGIN_CAPABILITIES.targetPlatforms,
    slots: Object.fromEntries(
      Object.keys(PLUGIN_CAPABILITIES.slots).map(id => [
        id,
        capabilityStatus('slots', id, runtimeAvailable),
      ])
    ),
    permissions: Object.fromEntries(
      Object.keys(PLUGIN_CAPABILITIES.permissions).map(id => [
        id,
        capabilityStatus('permissions', id, runtimeAvailable),
      ])
    ),
  };
}

export function validateEntryPath(raw) {
  if (typeof raw !== 'string' || !raw || raw.length > 240) {
    throw new Error('INVALID_ARCHIVE: 路径长度非法');
  }
  if (raw.startsWith('/') || raw.includes('\\')) {
    throw new Error(`INVALID_ARCHIVE: 禁止的路径字符 (${raw})`);
  }
  for (let i = 0; i < raw.length; i++) {
    const code = raw.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      throw new Error(`INVALID_ARCHIVE: 包含控制字符 (${raw})`);
    }
  }
  const trimmed = raw.replace(/\/+$/, '');
  if (!trimmed) throw new Error('INVALID_ARCHIVE: 空目录条目');
  const segs = trimmed.split('/');
  for (const seg of segs) {
    if (!seg || seg === '.' || seg === '..' || seg.includes(':')) {
      throw new Error(`INVALID_ARCHIVE: 路径越界或非法段 (${raw})`);
    }
  }
  return segs.join('/');
}

export function isValidPluginId(id, allowBuiltin = false) {
  if (typeof id !== 'string' || id.length < 3 || id.length > 80) return false;
  if (!allowBuiltin && id.startsWith('builtin.')) return false;
  if (!ID_RE.test(id)) return false;
  return id.split('.').every(seg => !seg.endsWith('-'));
}

// 包内只允许声明宿主提供的区域和属性，选择器与 CSS 属性由宿主生成。
function validClientStyle(key, value) {
  const { options, surfaces, properties, types } = CONTRACT.clientTheme;
  let type = Object.hasOwn(options, key) ? options[key] : null;
  if (!type) {
    const [surface, prop, extra] = key.split('.');
    if (
      extra !== undefined ||
      !surfaces.includes(surface) ||
      !Object.hasOwn(properties, prop)
    )
      return false;
    type = properties[prop];
  }
  if (Array.isArray(type)) return type.includes(value);
  if (type === 'opacity')
    return /^(0(\.[0-9]{1,3})?|1(\.0{1,3})?)$/.test(value);
  if (type === 'duration') return /^[1-9][0-9]{1,2}ms$/.test(value);
  if (type === 'curve') {
    const coordinates = value.split(',');
    return (
      coordinates.length === 4 &&
      coordinates.every(part =>
        /^(0(\.[0-9]{1,3})?|1(\.0{1,3})?)$/.test(part.trim())
      )
    );
  }
  if (type === 'color')
    return (
      value.length <= 64 && (HEX_RE.test(value) || COLOR_FN_RE.test(value))
    );
  if (type === 'hex') return /^#[0-9a-fA-F]{6}$/.test(value);
  if (type === 'radius') {
    const match = value.match(LENGTH_RE);
    return (
      value === '0' ||
      (match?.[3] === types.radius.unit && Number(match[2]) <= types.radius.max)
    );
  }
  return types[type].includes(value);
}

export function validateThemeTokens(tokens, global = true) {
  if (!tokens || typeof tokens !== 'object' || Array.isArray(tokens)) {
    throw new Error('INVALID_MANIFEST: 主题文件必须是 JSON 对象');
  }
  const entries = Object.entries(tokens);
  if (entries.length > LIMITS.maxTokens) {
    throw new Error('INVALID_MANIFEST: 主题变量数量超出上限');
  }
  const clean = {};
  for (const [name, raw] of entries) {
    const key = global && name.startsWith('dark.') ? name.slice(5) : name;
    if (typeof raw !== 'string') {
      throw new Error(`INVALID_MANIFEST: 主题变量 ${key} 必须为字符串`);
    }
    const val = raw.trim();
    if (COLOR_TOKENS.has(key)) {
      if (val.length > 64 || (!HEX_RE.test(val) && !COLOR_FN_RE.test(val))) {
        throw new Error(`INVALID_MANIFEST: 非法的颜色值 (${key}: ${val})`);
      }
      clean[name] = val;
    } else if (LENGTH_TOKENS.has(key)) {
      const m = val.match(LENGTH_RE);
      const num = m && m[2] !== undefined ? Number(m[2]) : 0;
      if (!m || !Number.isFinite(num) || num < 0 || num > 200) {
        throw new Error(`INVALID_MANIFEST: 非法的长度值 (${key}: ${val})`);
      }
      clean[name] = val;
    } else if (NUMBER_TOKENS.has(key)) {
      const num = Number(val);
      if (!Number.isFinite(num) || num < 0 || num > 3) {
        throw new Error(`INVALID_MANIFEST: 非法的数值 (${key}: ${val})`);
      }
      clean[name] = String(num);
    } else if (global && validClientStyle(key, val)) {
      clean[name] = val;
    } else {
      throw new Error(`INVALID_MANIFEST: 未允许的主题变量 (${key})`);
    }
  }
  return clean;
}

const PLUGIN_ACTION_RE = /^plugin\.[a-zA-Z0-9_-]{1,40}$/;

export function isPluginCustomAction(action) {
  return typeof action === 'string' && PLUGIN_ACTION_RE.test(action);
}

// 子槽直接使用宿主叶节点，复用当前视图的权限和订阅。
export function resolveViewNode(node) {
  if (node.type !== 'SlotEmbed') return node;
  const defaults = PLUGIN_CAPABILITIES.embeddedSlots;
  if (
    typeof node.slot !== 'string' ||
    !Object.hasOwn(defaults, node.slot) ||
    node.children !== undefined
  ) {
    throw new Error('INVALID_MANIFEST: 只能嵌入内置播放子槽，且不能包含子节点');
  }
  return defaults[node.slot];
}

// 页面区域只引用宿主组件，既不接受脚本操作，也不将用户数据传给主题。
export function validateClientLayout(slot, root) {
  const regions = CONTRACT.clientRegions[slot];
  const seen = new Set();
  let count = 0;
  function visit(node, depth) {
    if (++count > LIMITS.maxNodes || depth > LIMITS.maxTreeDepth)
      throw new Error('INVALID_MANIFEST: 页面布局超出上限');
    if (node?.type === 'Region') {
      if (
        !regions?.includes(node.name) ||
        (node.title !== undefined &&
          (typeof node.title !== 'string' ||
            Array.from(node.title).length > 80)) ||
        seen.has(node.name) ||
        node.children !== undefined ||
        node.action !== undefined
      )
        throw new Error('INVALID_MANIFEST: 无效或重复的页面区域');
      seen.add(node.name);
      return;
    }
    if (
      !['Row', 'Column', 'Card'].includes(node?.type) ||
      node.action !== undefined ||
      !Array.isArray(node.children) ||
      !node.children.length
    )
      throw new Error('INVALID_MANIFEST: 无效的页面容器');
    for (const child of node.children) visit(child, depth + 1);
  }
  visit(root, 1);
  if (
    slot === 'client.navigation' &&
    !['home', 'explore', 'library', 'settings'].every(name => seen.has(name))
  )
    throw new Error('INVALID_MANIFEST: 导航缺少必要入口');
  return true;
}

export function validateViewTree(node, depth = 1, counter = { count: 0 }) {
  if (depth > LIMITS.maxTreeDepth) {
    throw new Error('INVALID_MANIFEST: 声明式布局嵌套层级超出上限');
  }
  counter.count += 1;
  if (counter.count > LIMITS.maxNodes) {
    throw new Error('INVALID_MANIFEST: 声明式布局节点数超出上限');
  }
  if (!node || typeof node !== 'object' || Array.isArray(node)) {
    throw new Error('INVALID_MANIFEST: 声明式布局节点必须为对象');
  }
  if (!ALLOWED_NODE_TYPES.has(node.type)) {
    throw new Error(`INVALID_MANIFEST: 未允许的组件类型 (${node.type})`);
  }
  resolveViewNode(node);
  if (
    node.action !== undefined &&
    !Object.hasOwn(CONTRACT.actions, node.action) &&
    !isPluginCustomAction(node.action)
  ) {
    throw new Error(`INVALID_MANIFEST: 未允许的操作标识 (${node.action})`);
  }
  if (node.children !== undefined) {
    if (!Array.isArray(node.children)) {
      throw new Error('INVALID_MANIFEST: children 必须是数组');
    }
    for (const child of node.children) {
      validateViewTree(child, depth + 1, counter);
    }
  }
  return true;
}

export function validateManifest(manifest, { allowBuiltin = false } = {}) {
  if (!manifest || typeof manifest !== 'object' || Array.isArray(manifest)) {
    throw new Error('INVALID_MANIFEST: 清单必须为对象');
  }
  if (manifest.manifestVersion !== CONTRACT.manifestVersion) {
    throw new Error('INCOMPATIBLE_VERSION: 不支持的清单版本');
  }
  if (!isValidPluginId(manifest.id, allowBuiltin)) {
    throw new Error(
      'INVALID_MANIFEST: 插件 ID 须为反向域名格式且不可使用 builtin.*'
    );
  }
  if (
    typeof manifest.name !== 'string' ||
    !manifest.name.trim() ||
    manifest.name.length > 80
  ) {
    throw new Error('INVALID_MANIFEST: 插件名称非法');
  }
  if (
    typeof manifest.version !== 'string' ||
    !SEMVER_RE.test(manifest.version)
  ) {
    throw new Error('INVALID_MANIFEST: 插件版本号须符合 SemVer');
  }
  const sdk = manifest.sdk;
  if (
    !sdk ||
    !Number.isInteger(sdk.min) ||
    !Number.isInteger(sdk.max) ||
    sdk.min <= 0 ||
    sdk.max < sdk.min ||
    HOST_SDK_VERSION < sdk.min ||
    HOST_SDK_VERSION > sdk.max
  ) {
    throw new Error(
      'INCOMPATIBLE_VERSION: 插件声明的 SDK 版本范围与当前宿主 v1 不兼容'
    );
  }
  if (
    !Array.isArray(manifest.targets) ||
    manifest.targets.length === 0 ||
    !manifest.targets.every(t => ALLOWED_TARGETS.has(t))
  ) {
    throw new Error('INVALID_MANIFEST: targets 包含未支持的平台');
  }
  if (
    !Array.isArray(manifest.contributes) ||
    manifest.contributes.length === 0
  ) {
    throw new Error('INVALID_MANIFEST: contributes 不能为空');
  }
  const perms = Array.isArray(manifest.permissions) ? manifest.permissions : [];
  const optPerms = Array.isArray(manifest.optionalPermissions)
    ? manifest.optionalPermissions
    : [];
  for (const perm of [...perms, ...optPerms]) {
    if (!ALLOWED_PERMISSIONS.has(perm)) {
      throw new Error(`INVALID_MANIFEST: 未知权限标识 (${perm})`);
    }
  }
  for (const perm of perms) {
    if (!capabilitySupportsManifest('permissions', perm, manifest, true)) {
      throw new Error('UNSUPPORTED_CAPABILITY: 必需权限 ' + perm + ' 尚未实现');
    }
  }
  const workerEntry = manifest.entry?.worker;
  if (workerEntry !== undefined) {
    const norm = validateEntryPath(workerEntry);
    if (!norm.startsWith('scripts/') || !norm.endsWith('.js')) {
      throw new Error('INVALID_MANIFEST: entry.worker 必须位于 scripts/*.js');
    }
  }
  const hasWorker = typeof workerEntry === 'string' && workerEntry.length > 0;
  const reqSet = new Set(perms);
  for (const contrib of manifest.contributes) {
    const slotMeta = CONTRACT.slots[contrib?.slot];
    if (!slotMeta) {
      throw new Error(`INVALID_MANIFEST: 未允许的槽位 (${contrib?.slot})`);
    }
    if (!capabilityImplemented('slots', contrib.slot)) {
      throw new Error(
        'UNSUPPORTED_CAPABILITY: 槽位 ' + contrib.slot + ' 尚无宿主挂点'
      );
    }
    if (!reqSet.has(slotMeta.requiredPermission)) {
      throw new Error(
        `PLUGIN_DENIED: 槽位 ${contrib.slot} 缺少必需权限 ${slotMeta.requiredPermission}`
      );
    }
    if (!matchesTarget(manifest.targets, contrib)) {
      throw new Error(
        `INVALID_MANIFEST: 槽位 ${contrib.slot} 与目标平台不匹配`
      );
    }
    if (contrib.slot === 'theme.tokens') {
      if (typeof contrib.tokens !== 'string' || !contrib.tokens) {
        throw new Error('INVALID_MANIFEST: theme.tokens 缺少 tokens 文件路径');
      }
      if (
        contrib.scope !== undefined &&
        contrib.scope !== 'global' &&
        !isPlayerViewSlot(contrib.scope)
      ) {
        throw new Error(
          `INVALID_MANIFEST: 无效的主题作用域 (${contrib.scope})`
        );
      }
    } else if (contrib.slot === 'policy.next') {
      if (!hasWorker) {
        throw new Error(
          'INVALID_MANIFEST: policy.next 槽位必须声明 entry.worker 脚本入口'
        );
      }
    } else if (typeof contrib.view !== 'string' || !contrib.view) {
      throw new Error(
        `INVALID_MANIFEST: 槽位 ${contrib.slot} 缺少 view 布局文件`
      );
    }
  }
  if (manifest.assets != null) {
    if (
      !manifest.contributes.some(
        c => c.slot === 'theme.tokens' && (c.scope || 'global') === 'global'
      )
    )
      throw new Error('INVALID_MANIFEST: 主题资源需声明全局主题');
    assetEntries(manifest.assets);
  }
  if (
    manifest.config?.schemaVersion !== undefined &&
    (!Number.isInteger(manifest.config.schemaVersion) ||
      manifest.config.schemaVersion < 1)
  ) {
    throw new Error('INVALID_MANIFEST: config.schemaVersion 必须 >= 1');
  }
  return true;
}

export function migrateConfigCopy(oldVersion, oldValues, targetSpec = {}) {
  const targetVersion = Math.max(1, Number(targetSpec.schemaVersion || 1));
  let version = Math.max(1, Number(oldVersion || 1));
  const current = { ...(oldValues || {}) };
  if (version > targetVersion) {
    throw new Error('MIGRATION_FAILED: 现有插件配置版本高于目标包支持版本');
  }
  const migrations = Array.isArray(targetSpec.migrations)
    ? targetSpec.migrations
    : [];
  while (version < targetVersion) {
    const step = migrations.find(
      s => s.from === version && s.to > version && s.to <= targetVersion
    );
    if (!step) {
      throw new Error(
        `MIGRATION_FAILED: 缺少从配置版本 ${version} 升级到 ${targetVersion} 的迁移步骤`
      );
    }
    for (const req of step.requireKeys || []) {
      if (!Object.hasOwn(current, req)) {
        throw new Error(`MIGRATION_FAILED: 配置迁移缺少必需字段 (${req})`);
      }
    }
    for (const [oldK, newK] of Object.entries(step.rename || {})) {
      if (Object.hasOwn(current, oldK)) {
        current[newK] = current[oldK];
        delete current[oldK];
      }
    }
    for (const [k, v] of Object.entries(step.defaults || {})) {
      if (!Object.hasOwn(current, k)) current[k] = structuredClone(v);
    }
    version = step.to;
  }
  for (const [k, v] of Object.entries(targetSpec.defaults || {})) {
    if (!Object.hasOwn(current, k)) current[k] = structuredClone(v);
  }
  return { schemaVersion: targetVersion, values: current };
}

// ── 轻量浏览器侧 ZIP（Stored + raw Deflate）解包与校验，供 Web / 测试导入 .ypmplugin ──

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let j = 0; j < 8; j++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[i] = c >>> 0;
  }
  return t;
})();

function crc32(bytes) {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) {
    c = CRC_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

async function inflateRawBounded(bytes, maxLen) {
  if (typeof DecompressionStream === 'undefined') {
    throw new Error('INVALID_ARCHIVE: 当前环境不支持 Deflate 解压');
  }
  const stream = new Blob([bytes])
    .stream()
    .pipeThrough(new DecompressionStream('deflate-raw'));
  const reader = stream.getReader();
  const chunks = [];
  let total = 0;
  for (let step = await reader.read(); !step.done; step = await reader.read()) {
    const { value } = step;
    total += value.byteLength;
    if (total > maxLen) {
      await reader.cancel();
      throw new Error('INVALID_ARCHIVE: 解压内容超出体积限制');
    }
    chunks.push(value);
  }
  const out = new Uint8Array(total);
  let off = 0;
  for (const c of chunks) {
    out.set(c, off);
    off += c.byteLength;
  }
  return out;
}

async function digestHex(bytes) {
  if (globalThis.crypto?.subtle?.digest) {
    const hash = await globalThis.crypto.subtle.digest('SHA-256', bytes);
    return Array.from(new Uint8Array(hash))
      .map(b => b.toString(16).padStart(2, '0'))
      .join('');
  }
  return 'crc-' + crc32(bytes).toString(16).padStart(8, '0');
}

export async function unpackPluginZip(buffer) {
  const data = buffer instanceof Uint8Array ? buffer : new Uint8Array(buffer);
  if (data.byteLength > LIMITS.maxPackageBytes) {
    throw new Error('INVALID_ARCHIVE: 插件包体积超过 4 MiB 上限');
  }
  if (data.byteLength < 22) {
    throw new Error('INVALID_ARCHIVE: 包体过短，不是有效的 ZIP 容器');
  }
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  let eocd = -1;
  const minOff = Math.max(0, data.byteLength - 22 - 65535);
  for (let off = data.byteLength - 22; off >= minOff; off--) {
    if (view.getUint32(off, true) === 0x06054b50) {
      const commentLen = view.getUint16(off + 20, true);
      if (off + 22 + commentLen === data.byteLength) {
        eocd = off;
        break;
      }
    }
  }
  if (eocd < 0) throw new Error('INVALID_ARCHIVE: 未找到 ZIP 目录尾记录');
  const totalEntries = view.getUint16(eocd + 10, true);
  const cdSize = view.getUint32(eocd + 12, true);
  const cdOffset = view.getUint32(eocd + 16, true);
  if (totalEntries === 0 || totalEntries > LIMITS.maxEntries) {
    throw new Error('INVALID_ARCHIVE: 插件包条目数超出限制');
  }
  if (cdOffset + cdSize > eocd) {
    throw new Error('INVALID_ARCHIVE: 中央目录区间越界');
  }

  const decoder = new TextDecoder('utf-8', { fatal: true });
  const files = {};
  const seenLower = new Set();
  let totalExtracted = 0;
  let pos = cdOffset;

  for (let i = 0; i < totalEntries; i++) {
    if (
      pos + 46 > cdOffset + cdSize ||
      view.getUint32(pos, true) !== 0x02014b50
    ) {
      throw new Error('INVALID_ARCHIVE: 中央目录条目损坏');
    }
    const verMade = view.getUint16(pos + 4, true);
    const flags = view.getUint16(pos + 8, true);
    const method = view.getUint16(pos + 10, true);
    const expectedCrc = view.getUint32(pos + 16, true);
    const compSize = view.getUint32(pos + 20, true);
    const uncompSize = view.getUint32(pos + 24, true);
    const nameLen = view.getUint16(pos + 28, true);
    const extraLen = view.getUint16(pos + 30, true);
    const commentLen = view.getUint16(pos + 32, true);
    const extAttr = view.getUint32(pos + 38, true);
    const lfhOffset = view.getUint32(pos + 42, true);
    if (flags & 1) throw new Error('INVALID_ARCHIVE: 不支持加密 ZIP 条目');

    const rawName = decoder.decode(data.subarray(pos + 46, pos + 46 + nameLen));
    pos += 46 + nameLen + extraLen + commentLen;

    const hostOs = verMade >> 8;
    const unixMode = (extAttr >>> 16) & 0o170000;
    if ((hostOs === 3 || unixMode !== 0) && unixMode === 0o120000) {
      throw new Error(`INVALID_ARCHIVE: 禁止符号链接条目 (${rawName})`);
    }
    if (rawName.endsWith('/')) {
      validateEntryPath(rawName);
      continue;
    }
    const norm = validateEntryPath(rawName);
    const lower = norm.toLowerCase();
    if (seenLower.has(lower)) {
      throw new Error(`INVALID_ARCHIVE: 存在重名或大小写冲突条目 (${norm})`);
    }
    seenLower.add(lower);
    if (uncompSize > LIMITS.maxEntryBytes) {
      throw new Error(`INVALID_ARCHIVE: 单文件超出 2 MiB 上限 (${norm})`);
    }
    if (totalExtracted + uncompSize > LIMITS.maxExtractedBytes) {
      throw new Error('INVALID_ARCHIVE: 解压总大小超出 12 MiB 上限');
    }
    if (
      lfhOffset + 30 > data.byteLength ||
      view.getUint32(lfhOffset, true) !== 0x04034b50
    ) {
      throw new Error(`INVALID_ARCHIVE: 本地文件头损坏 (${norm})`);
    }
    const lfhNameLen = view.getUint16(lfhOffset + 26, true);
    const lfhExtraLen = view.getUint16(lfhOffset + 28, true);
    const start = lfhOffset + 30 + lfhNameLen + lfhExtraLen;
    if (start + compSize > cdOffset) {
      throw new Error(`INVALID_ARCHIVE: 条目压缩数据区间越界 (${norm})`);
    }
    const payload = data.subarray(start, start + compSize);
    let content;
    if (method === 0) {
      if (compSize !== uncompSize) {
        throw new Error(`INVALID_ARCHIVE: 存储条目长度不一致 (${norm})`);
      }
      content = payload.slice();
    } else if (method === 8) {
      const budget = Math.min(
        LIMITS.maxEntryBytes,
        LIMITS.maxExtractedBytes - totalExtracted
      );
      content = await inflateRawBounded(payload, budget);
      if (content.byteLength !== uncompSize) {
        throw new Error(`INVALID_ARCHIVE: 解压大小与头声明不符 (${norm})`);
      }
    } else {
      throw new Error(`INVALID_ARCHIVE: 不支持的压缩方法 ${method}`);
    }
    if (crc32(content) !== expectedCrc) {
      throw new Error(`INVALID_ARCHIVE: CRC32 校验失败 (${norm})`);
    }
    totalExtracted += uncompSize;
    files[norm] = content;
  }

  return { sha256: await digestHex(data), files };
}

export async function validatePluginArchive(buffer) {
  const { sha256, files } = await unpackPluginZip(buffer);
  const decoder = new TextDecoder('utf-8', { fatal: true });
  if (!files['manifest.json']) {
    throw new Error('INVALID_MANIFEST: 压缩包根目录缺少 manifest.json');
  }
  let manifest;
  try {
    manifest = JSON.parse(decoder.decode(files['manifest.json']));
  } catch {
    throw new Error('INVALID_MANIFEST: manifest.json 解析失败');
  }
  validateManifest(manifest);
  const views = {};
  const themes = {};
  for (const contrib of manifest.contributes) {
    if (contrib.view) {
      const norm = validateEntryPath(contrib.view);
      if (!files[norm]) {
        throw new Error(`INVALID_MANIFEST: 缺少声明的视图文件 (${norm})`);
      }
      const parsed = JSON.parse(decoder.decode(files[norm]));
      if (Object.hasOwn(CONTRACT.clientRegions, contrib.slot))
        validateClientLayout(contrib.slot, parsed);
      else validateViewTree(parsed);
      views[norm] = parsed;
    }
    if (contrib.tokens) {
      const norm = validateEntryPath(contrib.tokens);
      if (!files[norm]) {
        throw new Error(`INVALID_MANIFEST: 缺少声明的主题文件 (${norm})`);
      }
      const parsed = JSON.parse(decoder.decode(files[norm]));
      themes[norm] = validateThemeTokens(
        parsed,
        (contrib.scope || 'global') === 'global'
      );
    }
  }
  const scripts = {};
  if (manifest.entry?.worker) {
    const norm = validateEntryPath(manifest.entry.worker);
    if (!files[norm]) {
      throw new Error(`INVALID_MANIFEST: 缺少声明的脚本入口 (${norm})`);
    }
    if (files[norm].length > (LIMITS.maxScriptBytes || 262144)) {
      throw new Error(`INVALID_MANIFEST: 脚本入口体积超出上限 (${norm})`);
    }
    scripts[norm] = decoder.decode(files[norm]);
  }
  const unsupportedOptionalPermissions = (
    manifest.optionalPermissions || []
  ).filter(
    permission =>
      !capabilitySupportsManifest('permissions', permission, manifest, true)
  );
  return {
    manifest,
    sha256,
    assetData: manifest.assets
      ? encodeThemeAssets(manifest.assets, files)
      : undefined,
    views,
    themes,
    scripts,
    unsupportedOptionalPermissions,
  };
}

/** 构造 Stored-mode `.ypmplugin` ZIP 二进制（供测试与本地导出使用） */
export function buildStoredPluginZip(fileMap) {
  const encoder = new TextEncoder();
  const entries = Object.entries(fileMap).map(([name, val]) => ({
    nameBytes: encoder.encode(name),
    content:
      val instanceof Uint8Array
        ? val
        : encoder.encode(typeof val === 'string' ? val : JSON.stringify(val)),
  }));
  const parts = [];
  const cdParts = [];
  let offset = 0;
  for (const { nameBytes, content } of entries) {
    const crc = crc32(content);
    const lfh = new Uint8Array(30 + nameBytes.length);
    const lv = new DataView(lfh.buffer);
    lv.setUint32(0, 0x04034b50, true);
    lv.setUint16(4, 20, true);
    lv.setUint32(14, crc, true);
    lv.setUint32(18, content.length, true);
    lv.setUint32(22, content.length, true);
    lv.setUint16(26, nameBytes.length, true);
    lfh.set(nameBytes, 30);
    parts.push(lfh, content);

    const cd = new Uint8Array(46 + nameBytes.length);
    const cv = new DataView(cd.buffer);
    cv.setUint32(0, 0x02014b50, true);
    cv.setUint16(4, (3 << 8) | 20, true);
    cv.setUint16(6, 20, true);
    cv.setUint32(16, crc, true);
    cv.setUint32(20, content.length, true);
    cv.setUint32(24, content.length, true);
    cv.setUint16(28, nameBytes.length, true);
    cv.setUint32(42, offset, true);
    cd.set(nameBytes, 46);
    cdParts.push(cd);
    offset += lfh.length + content.length;
  }
  const cdSize = cdParts.reduce((sum, b) => sum + b.length, 0);
  const eocd = new Uint8Array(22);
  const ev = new DataView(eocd.buffer);
  ev.setUint32(0, 0x06054b50, true);
  ev.setUint16(8, entries.length, true);
  ev.setUint16(10, entries.length, true);
  ev.setUint32(12, cdSize, true);
  ev.setUint32(16, offset, true);

  const total = offset + cdSize + eocd.length;
  const result = new Uint8Array(total);
  let cursor = 0;
  for (const chunk of [...parts, ...cdParts, eocd]) {
    result.set(chunk, cursor);
    cursor += chunk.length;
  }
  return result;
}
