import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';
import {
  DEFAULT_ROOT_DIR,
  checkBundleModuleGraph,
  checkSourceBoundaries,
  createModuleBoundaryPlugin,
  formatViolations,
} from '../../scripts/check-module-boundaries.mjs';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const SCRIPT_PATH = path.resolve(
  TEST_DIR,
  '../../scripts/check-module-boundaries.mjs'
);

const tempRoots: string[] = [];

function createFixtureProject(files: Record<string, string>) {
  const rootDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ypm-boundaries-'));
  tempRoots.push(rootDir);
  for (const [relPath, content] of Object.entries(files)) {
    const absPath = path.join(rootDir, relPath);
    fs.mkdirSync(path.dirname(absPath), { recursive: true });
    fs.writeFileSync(absPath, content, 'utf-8');
  }
  return rootDir;
}

afterEach(() => {
  while (tempRoots.length > 0) {
    const dir = tempRoots.pop();
    if (dir && fs.existsSync(dir)) {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
});

describe('模块依赖边界与普通发行隔离检查', () => {
  it('真实仓库源码满足核心模块依赖边界', () => {
    const result = checkSourceBoundaries({ rootDir: DEFAULT_ROOT_DIR });
    expect(result.checkedFiles).toBeGreaterThan(0);
    expect(result.violations, formatViolations(result.violations)).toEqual([]);
    expect(result.ok).toBe(true);
  });

  it('拦截播放域通过静态导入、动态导入、重导出与别名逆向依赖 UI 或 Player facade', () => {
    const rootDir = createFixtureProject({
      'src/utils/Player.js': 'export default class Player {}\n',
      'src/views/Home.vue': '<template><div /></template>\n',
      'src/components/Button.vue': '<template><button /></template>\n',
      'src/shells/desktopShell.js': 'export const shell = "desktop";\n',
      'src/playback/client/badImports.js': [
        "import Player from '@/utils/Player';",
        "export { default as Button } from '../../components/Button.vue';",
        "export * from '@/shells/activeShell';",
        'export async function loadHome() {',
        "  return import('../../views/Home.vue');",
        '}',
        'export async function loadFacade() {',
        '  return import(`@/utils/Player`);',
        '}',
        'export const ref = Player;',
      ].join('\n'),
    });

    const result = checkSourceBoundaries({ rootDir });
    expect(result.ok).toBe(false);
    expect(result.violations).toHaveLength(5);

    expect(
      result.violations.map(v => ({
        ruleId: v.ruleId,
        kind: v.kind,
        importer: v.importer,
        line: v.line,
        resolved: v.resolved,
      }))
    ).toEqual([
      {
        ruleId: 'playback-no-ui-or-facade',
        kind: 'import',
        importer: 'src/playback/client/badImports.js',
        line: 1,
        resolved: 'src/utils/Player.js',
      },
      {
        ruleId: 'playback-no-ui-or-facade',
        kind: 're-export',
        importer: 'src/playback/client/badImports.js',
        line: 2,
        resolved: 'src/components/Button.vue',
      },
      {
        ruleId: 'playback-no-ui-or-facade',
        kind: 're-export',
        importer: 'src/playback/client/badImports.js',
        line: 3,
        resolved: 'src/shells/desktopShell.js',
      },
      {
        ruleId: 'playback-no-ui-or-facade',
        kind: 'dynamic-import',
        importer: 'src/playback/client/badImports.js',
        line: 5,
        resolved: 'src/views/Home.vue',
      },
      {
        ruleId: 'playback-no-ui-or-facade',
        kind: 'dynamic-import',
        importer: 'src/playback/client/badImports.js',
        line: 8,
        resolved: 'src/utils/Player.js',
      },
    ]);
  });

  it('精确报告 .vue 单文件组件中违规导入的原文件行号', () => {
    const rootDir = createFixtureProject({
      'src/utils/Player.js': 'export default {};\n',
      'src/playback/native/Panel.vue': [
        '<template>',
        '  <div>panel</div>',
        '</template>',
        '<script setup>',
        'const label = "ok";',
        "import Player from '@/utils/Player';",
        'console.log(label, Player);',
        '</script>',
      ].join('\n'),
    });

    const result = checkSourceBoundaries({ rootDir });
    expect(result.ok).toBe(false);
    expect(result.violations).toHaveLength(1);
    expect(result.violations[0]).toMatchObject({
      ruleId: 'playback-no-ui-or-facade',
      kind: 'import',
      importer: 'src/playback/native/Panel.vue',
      line: 6,
      resolved: 'src/utils/Player.js',
    });
  });

  it('拦截普通发行源码引入实验脚本、基准脚本或测试模块，并忽略注释与字符串中的伪导入', () => {
    const rootDir = createFixtureProject({
      'scripts/pc-audio-benchmark.mjs': 'export const bench = 1;\n',
      'src/experiments/proto.js': 'export const exp = 1;\n',
      'src/utils/audio.benchmark.js': 'export const b = 1;\n',
      'src/__tests__/helper.js': 'export const helper = 1;\n',
      'src/utils/good.js': [
        "// import bad from '../../scripts/pc-audio-benchmark.mjs';",
        'export const doc = "import(\'../../scripts/pc-audio-benchmark.mjs\')";',
      ].join('\n'),
      'src/utils/bad.js': [
        "import { bench } from '../../scripts/pc-audio-benchmark.mjs';",
        "import { exp } from '@/experiments/proto';",
        "import { b } from './audio.benchmark';",
        "import { helper } from '@/__tests__/helper';",
        'export { bench, exp, b, helper };',
      ].join('\n'),
    });

    const result = checkSourceBoundaries({ rootDir });
    expect(result.ok).toBe(false);
    expect(
      result.violations.map(v => ({
        ruleId: v.ruleId,
        importer: v.importer,
        line: v.line,
        resolved: v.resolved,
      }))
    ).toEqual([
      {
        ruleId: 'app-no-experiment-or-benchmark',
        importer: 'src/utils/bad.js',
        line: 1,
        resolved: 'scripts/pc-audio-benchmark.mjs',
      },
      {
        ruleId: 'app-no-experiment-or-benchmark',
        importer: 'src/utils/bad.js',
        line: 2,
        resolved: 'src/experiments/proto.js',
      },
      {
        ruleId: 'app-no-experiment-or-benchmark',
        importer: 'src/utils/bad.js',
        line: 3,
        resolved: 'src/utils/audio.benchmark.js',
      },
      {
        ruleId: 'app-no-experiment-or-benchmark',
        importer: 'src/utils/bad.js',
        line: 4,
        resolved: 'src/__tests__/helper.js',
      },
    ]);
  });

  it('检查 Vite 产物模块图并通过插件钩子阻断实验与基准脚本进入普通构建', () => {
    const rootDir = createFixtureProject({
      'src/main.js': 'export const ok = true;\n',
    });

    const cleanBundle = {
      'assets/index-12345678.js': {
        type: 'chunk',
        facadeModuleId: path.join(rootDir, 'src/main.js'),
        moduleIds: [
          '\0vite/modulepreload-polyfill.js',
          path.join(rootDir, 'node_modules/vue/dist/vue.runtime.esm-bundler.js'),
          path.join(rootDir, 'src/main.js'),
        ],
      },
    };
    expect(checkBundleModuleGraph({ rootDir, bundle: cleanBundle }).ok).toBe(
      true
    );

    const dirtyBundle = {
      'assets/index-12345678.js': {
        type: 'chunk',
        facadeModuleId: path.join(rootDir, 'src/main.js'),
        moduleIds: [
          path.join(rootDir, 'src/main.js'),
          path.join(rootDir, 'scripts/pc-audio-benchmark.mjs'),
          path.join(rootDir, 'src/experiments/audioLab.js?raw'),
        ],
      },
    };

    const dirtyResult = checkBundleModuleGraph({
      rootDir,
      bundle: dirtyBundle,
    });
    expect(dirtyResult.ok).toBe(false);
    expect(dirtyResult.violations.map(v => v.resolved)).toEqual([
      'scripts/pc-audio-benchmark.mjs',
      'src/experiments/audioLab.js',
    ]);

    const plugin = createModuleBoundaryPlugin({ checkSourceOnBuild: false });
    plugin.configResolved({ root: rootDir, build: { ssr: false } });
    expect(() => plugin.generateBundle({}, cleanBundle)).not.toThrow();
    expect(() => plugin.generateBundle({}, dirtyBundle)).toThrow(
      /scripts\/pc-audio-benchmark\.mjs/
    );
  });

  it('支持独立 CLI 执行并在存在违规时返回非零退出码', () => {
    const cleanRoot = createFixtureProject({
      'src/playback/contract.js': 'export const VERSION = 1;\n',
      'src/views/Home.vue':
        '<script setup>import { VERSION } from "@/playback/contract"; console.log(VERSION);</script>\n',
    });

    const cleanStdout = execFileSync(
      process.execPath,
      [SCRIPT_PATH, '--root', cleanRoot, '--json'],
      { encoding: 'utf-8' }
    );
    expect(JSON.parse(cleanStdout)).toMatchObject({
      ok: true,
      violations: [],
    });

    const dirtyRoot = createFixtureProject({
      'src/utils/Player.js': 'export default {};\n',
      'src/playback/bad.js': "import Player from '@/utils/Player'; export { Player };\n",
    });

    let exitCode = 0;
    let stdout = '';
    try {
      execFileSync(
        process.execPath,
        [SCRIPT_PATH, '--root', dirtyRoot, '--json'],
        { encoding: 'utf-8' }
      );
    } catch (error: any) {
      exitCode = error.status;
      stdout = String(error.stdout || '');
    }

    expect(exitCode).toBe(1);
    const parsed = JSON.parse(stdout);
    expect(parsed.ok).toBe(false);
    expect(parsed.violations).toHaveLength(1);
    expect(parsed.violations[0]).toMatchObject({
      ruleId: 'playback-no-ui-or-facade',
      importer: 'src/playback/bad.js',
      line: 1,
      resolved: 'src/utils/Player.js',
    });
  });
});
