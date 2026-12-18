import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import viteConfig, {
  resolveBuildTarget,
  resolveHtmlInputs,
} from '../../vite.config.mjs';
import {
  OSD_HTML_ENTRY,
  OSD_PUBLIC_PATH,
  verifyOsdBuildArtifacts,
  verifyOsdSource,
} from '../../scripts/verify-osd-build.mjs';

const repoRoot = path.resolve(process.cwd());
const verifyScript = path.join(repoRoot, 'scripts', 'verify-osd-build.mjs');
const tempDirs: string[] = [];

function makeTempDir(prefix: string) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  tempDirs.push(dir);
  return dir;
}

function writeFile(filePath: string, content: string) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, content, 'utf8');
}

function withEnv<T>(
  overrides: Record<string, string | undefined>,
  fn: () => T
) {
  const keys = ['TAURI_BUILD', 'TAURI_ANDROID', 'TAURI_ENV_PLATFORM'];
  const saved = new Map<string, string | undefined>();
  for (const key of keys) {
    saved.set(key, process.env[key]);
    delete process.env[key];
  }
  for (const [key, value] of Object.entries(overrides)) {
    if (value !== undefined) process.env[key] = value;
  }
  try {
    return fn();
  } finally {
    for (const key of keys) {
      const prev = saved.get(key);
      if (prev === undefined) delete process.env[key];
      else process.env[key] = prev;
    }
  }
}

afterEach(() => {
  while (tempDirs.length > 0) {
    const dir = tempDirs.pop()!;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

describe('Phase 0 OSD 唯一源码入口校验', () => {
  it('当前仓库仅存在根目录 osd-lyrics.html 且不存在 public/osd-lyrics.html', () => {
    expect(() => verifyOsdSource({ rootDir: repoRoot })).not.toThrow();
  });

  it('存在重复副本、缺失入口或为空时立即报错', () => {
    const missingRoot = makeTempDir('ypm-osd-missing-');
    expect(() =>
      verifyOsdSource({ rootDir: missingRoot, requireOsd: true })
    ).toThrow(/缺少 OSD 唯一源码入口/);
    expect(() =>
      verifyOsdSource({ rootDir: missingRoot, requireOsd: false })
    ).not.toThrow();

    const dupPublic = makeTempDir('ypm-osd-dup-public-');
    writeFile(path.join(dupPublic, OSD_HTML_ENTRY), '<!doctype html>');
    writeFile(
      path.join(dupPublic, 'public', OSD_HTML_ENTRY),
      '<!doctype html>'
    );
    expect(() =>
      verifyOsdSource({ rootDir: dupPublic, requireOsd: false })
    ).toThrow(/检测到重复的 OSD 入口文件/);

    const emptyRoot = makeTempDir('ypm-osd-empty-');
    writeFile(path.join(emptyRoot, OSD_HTML_ENTRY), '');
    expect(() => verifyOsdSource({ rootDir: emptyRoot })).toThrow(/为空/);
  });
});

describe('Vite 构建目标、路径与开发服务器守卫', () => {
  it('正确解析 Windows / Android / Web 环境变量（含 0 与 false）', () => {
    expect(resolveBuildTarget({})).toEqual({
      isTauri: false,
      isAndroid: false,
    });
    expect(resolveBuildTarget({ TAURI_BUILD: '1' })).toEqual({
      isTauri: true,
      isAndroid: false,
    });
    expect(
      resolveBuildTarget({ TAURI_BUILD: '1', TAURI_ANDROID: '1' })
    ).toEqual({ isTauri: true, isAndroid: true });
    expect(resolveBuildTarget({ TAURI_ENV_PLATFORM: 'android' })).toEqual({
      isTauri: false,
      isAndroid: true,
    });
    expect(
      resolveBuildTarget({ TAURI_BUILD: '0', TAURI_ANDROID: 'false' })
    ).toEqual({ isTauri: false, isAndroid: false });
    expect(resolveHtmlInputs({ rootDir: repoRoot, isAndroid: false })).toEqual({
      index: path.resolve(repoRoot, 'index.html'),
      'osd-lyrics': path.resolve(repoRoot, OSD_HTML_ENTRY),
    });
    expect(resolveHtmlInputs({ rootDir: repoRoot, isAndroid: true })).toEqual({
      index: path.resolve(repoRoot, 'index.html'),
    });
  });

  it('Windows 与 Android 共享根路径与 Tauri 地址，且 Android 剔除 OSD 入口与开发路由', () => {
    const tauriConf = JSON.parse(
      fs.readFileSync(path.join(repoRoot, 'src-tauri/tauri.conf.json'), 'utf8')
    );
    const devUrl = new URL(tauriConf.build.devUrl);
    const distOrigin = new URL(tauriConf.build.frontendDist).origin;

    const resolveCfg = (env: Record<string, string>) =>
      withEnv(env, () =>
        (viteConfig as (ctx: { command: string; mode: string }) => any)({
          command: 'build',
          mode: 'production',
        })
      );

    const desktop = resolveCfg({ TAURI_BUILD: '1' });
    const android = resolveCfg({ TAURI_BUILD: '1', TAURI_ANDROID: '1' });
    const androidByPlatform = resolveCfg({
      TAURI_BUILD: '1',
      TAURI_ENV_PLATFORM: 'android',
    });

    for (const cfg of [desktop, android, androidByPlatform]) {
      expect(cfg.base).toBe('/');
      expect(cfg.server.host).toBe(devUrl.hostname);
      expect(cfg.server.port).toBe(Number(devUrl.port));
      expect(cfg.server.strictPort).toBe(true);
      expect(cfg.server.proxy['/api'].target).toBe(distOrigin);
      expect(cfg.server.proxy['/local'].target).toBe(distOrigin);
      expect(cfg.server.proxy['/audio-proxy'].target).toBe(distOrigin);
    }

    expect(desktop.build.rollupOptions.input).toEqual({
      index: path.resolve(repoRoot, 'index.html'),
      'osd-lyrics': path.resolve(repoRoot, OSD_HTML_ENTRY),
    });
    expect(android.build.rollupOptions.input).toEqual({
      index: path.resolve(repoRoot, 'index.html'),
    });
    expect(androidByPlatform.build.rollupOptions.input).toEqual({
      index: path.resolve(repoRoot, 'index.html'),
    });

    const getGuard = (cfg: any) =>
      cfg.plugins.find((p: any) => p?.name === 'ypm-osd-entry-guard');

    const desktopMiddlewares: Array<(...args: any[]) => void> = [];
    getGuard(desktop).configureServer({
      middlewares: { use: (fn: any) => desktopMiddlewares.push(fn) },
    });
    expect(desktopMiddlewares).toHaveLength(0);

    const androidMiddlewares: Array<(...args: any[]) => void> = [];
    getGuard(android).configureServer({
      middlewares: { use: (fn: any) => androidMiddlewares.push(fn) },
    });
    expect(androidMiddlewares).toHaveLength(1);
    const mw = androidMiddlewares[0];

    for (const blockedUrl of [OSD_PUBLIC_PATH, `//${OSD_HTML_ENTRY}?open=1`]) {
      const res = {
        statusCode: 200,
        setHeader: vi.fn(),
        end: vi.fn(),
      };
      const next = vi.fn();
      mw({ url: blockedUrl }, res, next);
      expect(res.statusCode).toBe(404);
      expect(res.end).toHaveBeenCalledTimes(1);
      expect(next).not.toHaveBeenCalled();
    }

    const okRes = { statusCode: 200, setHeader: vi.fn(), end: vi.fn() };
    const next = vi.fn();
    mw({ url: '/index.html' }, okRes, next);
    expect(next).toHaveBeenCalledTimes(1);
    expect(okRes.statusCode).toBe(200);
  });
});

describe('构建产物断言与 CLI', () => {
  function seedValidDesktopDist() {
    const dist = makeTempDir('ypm-dist-desktop-');
    writeFile(
      path.join(dist, 'index.html'),
      '<!doctype html><script type="module" crossorigin src="/assets/index-Ab12_cD3.js"></script>'
    );
    writeFile(path.join(dist, 'assets/index-Ab12_cD3.js'), 'console.log(1);');
    writeFile(
      path.join(dist, OSD_HTML_ENTRY),
      '<!doctype html><script type="module" crossorigin src="/assets/osd-lyrics-Xy89-zA0.js"></script><link rel="modulepreload" href="/assets/lyrics-Qr45St67.js">'
    );
    writeFile(
      path.join(dist, 'assets/osd-lyrics-Xy89-zA0.js'),
      'console.log(2);'
    );
    writeFile(path.join(dist, 'assets/lyrics-Qr45St67.js'), 'export {};');
    return dist;
  }

  function seedValidAndroidDist() {
    const dist = makeTempDir('ypm-dist-android-');
    writeFile(
      path.join(dist, 'index.html'),
      '<!doctype html><script type="module" crossorigin src="/assets/index-Ab12_cD3.js"></script>'
    );
    writeFile(path.join(dist, 'assets/index-Ab12_cD3.js'), 'console.log(1);');
    return dist;
  }

  it('desktop 产物校验通过合法产物并拦截缺失/未打包/断链/相对路径', () => {
    const ok = seedValidDesktopDist();
    const res = verifyOsdBuildArtifacts({ distDir: ok, target: 'desktop' });
    expect(res.osdHtmlFiles).toEqual([OSD_HTML_ENTRY]);
    expect(res.osdReferencedAssets).toEqual([
      '/assets/lyrics-Qr45St67.js',
      '/assets/osd-lyrics-Xy89-zA0.js',
    ]);

    const missingHtml = seedValidDesktopDist();
    fs.unlinkSync(path.join(missingHtml, OSD_HTML_ENTRY));
    expect(() =>
      verifyOsdBuildArtifacts({ distDir: missingHtml, target: 'desktop' })
    ).toThrow(/必须且仅在根目录包含 osd-lyrics\.html/);

    const rawImport = seedValidDesktopDist();
    writeFile(
      path.join(rawImport, OSD_HTML_ENTRY),
      '<!doctype html><script type="module">import { x } from "./src/utils/lyrics.js";</script>'
    );
    expect(() =>
      verifyOsdBuildArtifacts({ distDir: rawImport, target: 'desktop' })
    ).toThrow(/未打包的源码路径/);

    const brokenPreload = seedValidDesktopDist();
    fs.unlinkSync(path.join(brokenPreload, 'assets/lyrics-Qr45St67.js'));
    expect(() =>
      verifyOsdBuildArtifacts({ distDir: brokenPreload, target: 'desktop' })
    ).toThrow(/引用的资源不存在/);

    const relativeAsset = seedValidDesktopDist();
    writeFile(
      path.join(relativeAsset, OSD_HTML_ENTRY),
      '<!doctype html><script type="module" src="./assets/osd-lyrics-Xy89-zA0.js"></script>'
    );
    expect(() =>
      verifyOsdBuildArtifacts({ distDir: relativeAsset, target: 'desktop' })
    ).toThrow(/根相对 \/assets\/ 路径/);
  });

  it('android 产物校验拒绝任何 OSD HTML 或残留 OSD chunk', () => {
    const ok = seedValidAndroidDist();
    expect(
      verifyOsdBuildArtifacts({ distDir: ok, target: 'android' }).osdHtmlFiles
    ).toEqual([]);

    const withHtml = seedValidAndroidDist();
    writeFile(path.join(withHtml, OSD_HTML_ENTRY), '<!doctype html>');
    expect(() =>
      verifyOsdBuildArtifacts({ distDir: withHtml, target: 'android' })
    ).toThrow(/不得包含 OSD HTML/);

    const withChunk = seedValidAndroidDist();
    writeFile(
      path.join(withChunk, 'assets/osd-lyrics-Xy89-zA0.js'),
      'console.log(2);'
    );
    expect(() =>
      verifyOsdBuildArtifacts({ distDir: withChunk, target: 'android' })
    ).toThrow(/不得包含 OSD 入口资源/);
  });

  it('CLI 可独立执行源码与产物断言并返回正确退出码', () => {
    const out = execFileSync(
      process.execPath,
      [verifyScript, '--skip-dist', '--target', 'desktop'],
      { cwd: repoRoot, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }
    );
    expect(out).toContain('OK (source-only)');

    const androidDist = seedValidAndroidDist();
    const okAndroid = execFileSync(
      process.execPath,
      [verifyScript, '--target', 'android', '--dist', androidDist],
      { cwd: repoRoot, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }
    );
    expect(okAndroid).toContain('OK target=android');

    const badAndroid = seedValidDesktopDist();
    expect(() =>
      execFileSync(
        process.execPath,
        [verifyScript, '--target', 'android', '--dist', badAndroid],
        { cwd: repoRoot, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }
      )
    ).toThrow();
  });
});
