import pages from './pages.json';
import chrome from './chrome.json';
import player from './player.json';
import lists from './lists.json';
import shell from './shell.json';
import schema from '../../../contracts/plugins/interface.v3.json';
import { validateOsd, defaultOsd } from '../osdPresentation';
import { validateRules } from '../surface';

export const defaultInterface = {
  type: 'Interface',
  templates: Object.freeze({
    ...pages,
    ...chrome,
    ...player,
    ...lists,
    ...shell,
  }),
  osd: defaultOsd,
};
const patterns = Object.fromEntries(
  Object.entries(schema.patterns).map(([k, v]) => [k, new RegExp(v, 'u')])
);
const container = new Set(['Row', 'Column', 'Glass', 'Box', 'Each', 'When']);
function requireValid(ok, reason) {
  if (!ok) throw new Error('INVALID_MANIFEST: 界面模板 ' + reason);
}
function field(value, rule) {
  if (Array.isArray(rule) && rule[0] === 'frame') {
    return (
      Array.isArray(value) &&
      value.length >= rule[1] &&
      value.length <= rule[2] &&
      value.every(
        frame =>
          frame &&
          typeof frame === 'object' &&
          !Array.isArray(frame) &&
          Object.entries(frame).every(([k, n]) => {
            if (!Object.hasOwn(schema.types.frame, k) || !Number.isInteger(n))
              return false;
            const [min, max] = schema.types.frame[k];
            return n >= min && n <= max;
          })
      )
    );
  }
  if (Array.isArray(rule)) return rule.includes(value);
  if (typeof rule === 'number')
    return Number.isInteger(value) && value >= 0 && value <= rule;
  if (rule === 'bool') return typeof value === 'boolean';
  return typeof value === 'string' && patterns[rule].test(value);
}

export function validateInterfaceView(view, manifest) {
  const hasPermission = id =>
    manifest?.permissions?.includes(id) &&
    (manifest.grantedPermissions === undefined ||
      manifest.grantedPermissions.includes(id));
  requireValid(
    manifest?.manifestVersion === 3 && hasPermission('ui.layout.replace'),
    '需要 v3 和布局权限'
  );
  requireValid(
    view?.type === 'Interface' &&
      Object.keys(view).every(k =>
        ['type', 'templates', 'rules', 'osd'].includes(k)
      ),
    '根节点无效'
  );
  if (view.osd !== undefined) validateOsd(view.osd);
  if (view.rules !== undefined) validateRules(view.rules);
  const map = view.templates;
  requireValid(
    map &&
      typeof map === 'object' &&
      !Array.isArray(map) &&
      Object.keys(map).length <= schema.limits.maxTemplates,
    '未提供模板表或数量超限'
  );
  let total = 0;
  for (const [key, tree] of Object.entries(map)) {
    requireValid(
      Object.hasOwn(defaultInterface.templates, key),
      '未知位置 ' + key
    );
    if (/^(player|lyrics|queue)\./.test(key))
      requireValid(
        hasPermission('ui.player.replace'),
        '需要播放界面权限 ui.player.replace'
      );
    const remaining = new Set(defaultInterface.templates[key].map(p => p.name));
    const visit = (nodes, depth, conditional, loop) => {
      requireValid(
        Array.isArray(nodes) &&
          nodes.length > 0 &&
          nodes.length <= 96 &&
          depth <= schema.limits.maxDepth,
        key + ' 容器越界'
      );
      for (const node of nodes) {
        requireValid(
          ++total <= schema.limits.maxNodes &&
            schema.nodeTypes.includes(node?.type),
          key + ' 节点越界'
        );
        const type = node.type;
        for (const [k, v] of Object.entries(node)) {
          if (k === 'type' || k === 'children') continue;
          requireValid(
            !k.endsWith('!') &&
              Object.hasOwn(schema.types.node, k) &&
              field(v, schema.types.node[k]),
            key + ' 非法字段 ' + k
          );
        }
        if (node.frames)
          requireValid(
            !node.motion && !['Part', 'Omit', 'When', 'Each'].includes(type),
            key + ' 动画只能绑定在独立节点上'
          );
        if (type === 'Part' || type === 'Omit') {
          requireValid(
            !conditional && remaining.delete(node.name),
            key + ' 未知、重复或有条件的部件 ' + node.name
          );
          if (type === 'Omit')
            requireValid(
              !schema.protectedPrefixes.some(p => key.startsWith(p)) &&
                !schema.protected[key]?.includes(node.name),
              key + ' 禁止隐藏 ' + node.name
            );
        }
        if (node.index !== undefined)
          requireValid(
            type === 'Part' && key === 'menu.content' && node.name === 'items',
            '索引仅用于菜单'
          );
        if (type === 'Button')
          requireValid(
            (node.toggle || node.action) && !/^(slider|button)\./.test(key),
            '按钮缺少动作或处于交互控件内'
          );
        if (type === 'Each' || type === 'When')
          requireValid(
            node.bind && !(loop && type === 'Each'),
            '绑定缺失或重复循环'
          );
        if (container.has(type))
          visit(
            node.children,
            depth + 1,
            conditional || type === 'When' || type === 'Each',
            loop || type === 'Each'
          );
        else requireValid(!Object.hasOwn(node, 'children'), '叶节点含子项');
      }
    };
    visit(tree, 1, false, false);
    requireValid(!remaining.size, key + ' 缺少 ' + [...remaining].join(','));
  }
  return true;
}

// 绑定只沿当前组件主动传入的纯数据取值，禁止原型链、任意表达式及函数调用。
export function pathValue(scope, path) {
  let v = scope;
  for (const key of path.split('.')) {
    if (
      v == null ||
      ['prototype', 'constructor', '__proto__'].includes(key) ||
      !Object.hasOwn(v, key)
    )
      return;
    v = v[key];
    if (typeof v === 'function') return;
  }
  return v;
}
export function allowedValues(name, permissions, values) {
  if (/^page\.(login|settings)/.test(name)) return {};
  const permission =
    name === 'player.panel' || name.startsWith('lyrics.')
      ? 'lyrics.read'
      : name.startsWith('player.')
        ? 'playback.read'
        : name.startsWith('queue.')
          ? 'queue.read'
          : null;
  if (permission && !permissions.includes(permission)) return {};
  if (name === 'track.row' || name === 'track.metadata') {
    if (!permissions.includes('playback.read')) {
      const visible = { ...values };
      delete visible.playing;
      delete visible.loading;
      return visible;
    }
  }
  return values;
}
export function allowedAction(name, permissions, actions, key) {
  if (
    !key ||
    !Object.hasOwn(actions, key) ||
    typeof actions[key] !== 'function' ||
    /^page\.(login|settings)/.test(name)
  )
    return;
  if (
    (/^(player|lyrics)\./.test(name) ||
      [
        'play',
        'pause',
        'enqueue',
        'shuffle',
        'repeat',
        'next',
        'previous',
        'mute',
        'like',
        'fm',
      ].includes(key)) &&
    !permissions.includes('playback.control')
  )
    return;
  return actions[key];
}
