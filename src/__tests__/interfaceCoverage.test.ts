import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { parse } from 'vue/compiler-sfc';
import schema from '../../contracts/plugins/interface.v3.json';
import {
  defaultInterface,
  validateInterfaceView,
} from '@/extensions/interface/runtime';

type Part = { type: 'Part'; name: string };
const layouts = new Map<string, Part[]>();
const external = {
  manifestVersion: 3,
  permissions: ['ui.layout.replace', 'ui.player.replace'],
};

for (const source of ['pages', 'chrome', 'lists', 'player', 'shell']) {
  const file = `src/extensions/interface/${source}.json`;
  const entries: Record<string, Part[]> = JSON.parse(
    readFileSync(file, 'utf8')
  );
  for (const [name, parts] of Object.entries(entries)) {
    if (layouts.has(name)) throw new Error(`${file} 重复注册了 ${name}`);
    layouts.set(name, parts);
  }
}

// 只统计直属的具名插槽，子布局单独核对。同名布局的不同调用点不能互相补齐缺项。
function inspect(file: string, used: Set<string>) {
  const { descriptor, errors } = parse(readFileSync(file, 'utf8'), {
    filename: file,
  });
  expect(errors, file).toEqual([]);
  const root = descriptor.template?.ast;
  if (!root) return;
  function visit(children: typeof root.children) {
    for (const node of children) {
      if (!('tag' in node)) continue;
      if (['InterfaceLayout', 'interface-layout'].includes(node.tag)) {
        const source = `${file}:${node.loc.start.line}`;
        const attr = node.props.find(prop => prop.name === 'name');
        const name = attr && 'value' in attr && attr.value?.content;
        if (!name) throw new Error(`${source} 缺少静态模板名`);
        const parts = layouts.get(name);
        if (!parts) throw new Error(`${source} 未注册模板 ${name}`);
        used.add(name);
        const slots: string[] = [];
        for (const child of node.children) {
          if (!('tag' in child)) continue;
          const slot = child.props.find(prop => prop.name === 'slot');
          const arg = slot && 'arg' in slot && slot.arg;
          if (
            child.tag !== 'template' ||
            !arg ||
            !('isStatic' in arg) ||
            !arg.isStatic
          )
            throw new Error(`${source} ${name} 需要静态具名插槽`);
          slots.push(arg.content);
        }
        const expected = parts.map(part => part.name);
        expect.soft(slots.sort(), `${source} ${name}`).toEqual(expected.sort());
      }
      visit(node.children);
    }
  }
  visit(root.children);
}

describe('默认界面与外部主题共用公开协议', () => {
  it('默认模板全部注册一次，且通过第三方主题相同的校验', () => {
    expect(defaultInterface.templates).toEqual(Object.fromEntries(layouts));
    for (const [name, parts] of layouts) {
      expect(parts.length, name).toBeGreaterThan(0);
      expect(
        parts.every(part => part.type === 'Part'),
        name
      ).toBe(true);
      expect(new Set(parts.map(part => part.name)).size, name).toBe(
        parts.length
      );
    }
    expect(validateInterfaceView(defaultInterface, external)).toBe(true);
  });

  it('逐个核对所有页面、嵌套组件和重复使用处的插槽，不保留未接线模板', () => {
    const used = new Set<string>();
    for (const file of readdirSync('src', { recursive: true })) {
      if (file.endsWith('.vue')) inspect(join('src', file), used);
    }
    expect([...used].sort()).toEqual([...layouts.keys()].sort());
  });

  it('作者速查表逐项列出所有默认部件及其顺序', () => {
    const doc = readFileSync('docs/THEME-TEMPLATES.md', 'utf8');
    const rows = Array.from(
      doc.matchAll(/^\| \x60([^\x60]+)\x60 \| ([^|]+) \|/gm),
      row => [row[1], row[2].replaceAll('**', '').split('、')] as const
    );
    expect(rows.length).toBe(layouts.size);
    const names = new Map(rows);
    for (const [name, parts] of layouts) {
      expect(names.get(name), name).toEqual(parts.map(p => p.name));
    }
  });

  it('受保护的键均有对应部件，外部模板无法以 Omit 隐藏它们', () => {
    const protectedParts = new Map(Object.entries(schema.protected));
    for (const prefix of schema.protectedPrefixes) {
      const names = [...layouts.keys()].filter(name => name.startsWith(prefix));
      expect(names.length, prefix).toBeGreaterThan(0);
      for (const name of names)
        protectedParts.set(
          name,
          layouts.get(name)!.map(part => part.name)
        );
    }
    for (const [name, required] of protectedParts) {
      const parts = layouts.get(name);
      if (!parts) throw new Error(`保护规则引用了未注册的模板 ${name}`);
      for (const key of required) {
        const label = `${name}.${key}`;
        expect(
          parts.some(part => part.name === key),
          label
        ).toBe(true);
        const nodes = parts.map(part =>
          part.name === key ? { type: 'Omit', name: key } : part
        );
        expect(
          () =>
            validateInterfaceView(
              { type: 'Interface', templates: { [name]: nodes } },
              external
            ),
          label
        ).toThrow(/INVALID_MANIFEST/);
      }
    }
  });
});
