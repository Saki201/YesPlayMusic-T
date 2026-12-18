// Vite 与独立校验共用入口规则，构建无需遍历仓库或依赖 Git 索引。
import { parseArgs } from 'node:util';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const INDEX_HTML_ENTRY = 'index.html';
export const OSD_HTML_ENTRY = 'osd-lyrics.html';
export const OSD_PUBLIC_PATH = `/${OSD_HTML_ENTRY}`;
const OSD_HTML_NAME_RE = /^osd-lyrics.*\.html$/i;
const OSD_ASSET_REL_RE = /^assets\/osd-lyrics[-.]/i;
const OSD_ENTRY_SCRIPT_RE = /^\/assets\/osd-lyrics-[A-Za-z0-9_-]{8}\.js$/;
const INDEX_ENTRY_SCRIPT_RE = /^\/assets\/index-[A-Za-z0-9_-]{8}\.js$/;
const RAW_SOURCE_SPECIFIER_RE =
  /(?:from\s+|import\s*\(|import\s+|(?:src|href)\s*=\s*)['"](?:\.\.?\/|\/)src\//i;

export function isTruthyEnv(value) {
  if (value === undefined || value === null) return false;
  const normalized = String(value).trim().toLowerCase();
  return normalized !== '' && normalized !== '0' && normalized !== 'false';
}

export function resolveTargetFromEnv(env = process.env) {
  const isAndroid =
    String(env.TAURI_ENV_PLATFORM || '')
      .trim()
      .toLowerCase() === 'android' || isTruthyEnv(env.TAURI_ANDROID);
  return isAndroid ? 'android' : 'desktop';
}

export function verifyOsdSource({
  rootDir,
  publicDir = path.resolve(rootDir, 'public'),
  requireOsd = true,
}) {
  const entry = path.join(rootDir, OSD_HTML_ENTRY);
  if (publicDir && fs.existsSync(path.join(publicDir, OSD_HTML_ENTRY))) {
    throw new Error('检测到重复的 OSD 入口文件，请移除 public/osd-lyrics.html');
  }
  const stat = fs.statSync(entry, { throwIfNoEntry: false });
  if (requireOsd && (!stat?.isFile() || !stat.size)) {
    throw new Error('缺少 OSD 唯一源码入口或文件为空 ' + entry);
  }
}

function collectHtmlReferences(html) {
  const scripts = [];
  const links = [];

  for (const match of html.matchAll(/<script\b([^>]*)>/gi)) {
    const attrs = match[1] || '';
    const typeMatch = attrs.match(/\btype\s*=\s*['"]([^'"]+)['"]/i);
    const srcMatch = attrs.match(/\bsrc\s*=\s*['"]([^'"]+)['"]/i);
    scripts.push({
      isModule: (typeMatch?.[1] || '').trim().toLowerCase() === 'module',
      src: srcMatch?.[1] || null,
    });
  }
  for (const match of html.matchAll(/<link\b([^>]*)>/gi)) {
    const attrs = match[1] || '';
    const hrefMatch = attrs.match(/\bhref\s*=\s*['"]([^'"]+)['"]/i);
    if (hrefMatch?.[1]) links.push(hrefMatch[1]);
  }
  return { scripts, links };
}

function stripQueryAndHash(ref) {
  return ref.split(/[?#]/, 1)[0];
}

function verifyReferencedAssets(distDir, htmlName, refs, errors) {
  const checked = new Set();
  for (const rawRef of refs) {
    const ref = stripQueryAndHash(rawRef);
    if (ref.startsWith('./assets/') || ref.startsWith('../assets/')) {
      errors.push(`${htmlName} 必须使用根相对 /assets/ 路径，发现: ${rawRef}`);
      continue;
    }
    if (!ref.startsWith('/assets/')) continue;
    if (checked.has(ref)) continue;
    checked.add(ref);

    const rel = ref.slice(1);
    const fullPath = path.resolve(distDir, rel);
    const relCheck = path.relative(distDir, fullPath);
    if (relCheck.startsWith('..') || path.isAbsolute(relCheck)) {
      errors.push(`${htmlName} 引用了越界资源路径: ${rawRef}`);
      continue;
    }
    if (!fs.existsSync(fullPath) || !fs.statSync(fullPath).isFile()) {
      errors.push(`${htmlName} 引用的资源不存在: ${rawRef}`);
    } else if (fs.statSync(fullPath).size === 0) {
      errors.push(`${htmlName} 引用的资源为空: ${rawRef}`);
    }
  }
  return Array.from(checked).sort();
}

function verifyPage(distDir, entry, pattern, errors) {
  const file = path.join(distDir, entry);
  if (!fs.statSync(file, { throwIfNoEntry: false })?.isFile()) {
    errors.push('缺少入口产物 ' + entry);
    return [];
  }
  const html = fs.readFileSync(file, 'utf8');
  if (RAW_SOURCE_SPECIFIER_RE.test(html))
    errors.push(entry + ' 包含未打包的源码路径');
  if (entry === INDEX_HTML_ENTRY && html.includes('osd-lyrics')) {
    errors.push('主入口引用了桌面歌词资源');
  }
  const { scripts, links } = collectHtmlReferences(html);
  if (
    !scripts.some(
      s => s.isModule && s.src && pattern.test(stripQueryAndHash(s.src))
    )
  ) {
    errors.push(entry + ' 缺少打包后的模块入口脚本');
  }
  const refs = scripts
    .map(s => s.src)
    .filter(Boolean)
    .concat(links);
  return verifyReferencedAssets(distDir, entry, refs, errors);
}

export function verifyOsdBuildArtifacts({ distDir, target = 'desktop' } = {}) {
  if (target !== 'desktop' && target !== 'android') {
    throw new Error(
      `[verify-osd-build] 不支持的 target: ${target}（仅支持 desktop 或 android）`
    );
  }

  const resolvedDist = path.resolve(distDir);
  if (
    !fs.existsSync(resolvedDist) ||
    !fs.statSync(resolvedDist).isDirectory()
  ) {
    throw new Error(`[verify-osd-build] 构建产物目录不存在: ${resolvedDist}`);
  }

  const errors = [];
  const files = fs.readdirSync(resolvedDist, {
    recursive: true,
    encoding: 'utf8',
  });
  const osdHtmlFiles = files.filter(f =>
    OSD_HTML_NAME_RE.test(path.basename(f))
  );
  const osdAssetFiles = files.filter(f =>
    OSD_ASSET_REL_RE.test(f.split(path.sep).join('/'))
  );
  verifyPage(resolvedDist, INDEX_HTML_ENTRY, INDEX_ENTRY_SCRIPT_RE, errors);
  let osdReferencedAssets = [];

  if (target === 'desktop') {
    if (osdHtmlFiles.length !== 1 || osdHtmlFiles[0] !== OSD_HTML_ENTRY) {
      errors.push(
        `desktop 构建产物必须且仅在根目录包含 ${OSD_HTML_ENTRY}，实际发现: [${osdHtmlFiles.join(', ')}]`
      );
    } else {
      osdReferencedAssets = verifyPage(
        resolvedDist,
        OSD_HTML_ENTRY,
        OSD_ENTRY_SCRIPT_RE,
        errors
      );
    }
  } else {
    if (osdHtmlFiles.length > 0) {
      errors.push(
        `android 构建产物不得包含 OSD HTML，实际发现: [${osdHtmlFiles.join(', ')}]`
      );
    }
    if (osdAssetFiles.length > 0) {
      errors.push(
        `android 构建产物不得包含 OSD 入口资源，实际发现: [${osdAssetFiles.join(', ')}]`
      );
    }
  }

  if (errors.length > 0) {
    throw new Error(
      `[verify-osd-build] ${target} 产物校验失败（${resolvedDist}）:\n- ${errors.join('\n- ')}`
    );
  }

  return {
    distDir: resolvedDist,
    target,
    osdHtmlFiles,
    osdAssetFiles,
    osdReferencedAssets,
  };
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const rootDir = fileURLToPath(new URL('../', import.meta.url));
  const { values } = parseArgs({
    options: {
      target: { type: 'string', default: resolveTargetFromEnv() },
      dist: { type: 'string', default: path.join(rootDir, 'dist') },
      'skip-dist': { type: 'boolean' },
    },
  });
  verifyOsdSource({ rootDir, requireOsd: values.target !== 'android' });
  if (values['skip-dist']) console.log('OK (source-only)');
  else {
    verifyOsdBuildArtifacts({ distDir: values.dist, target: values.target });
    console.log('OK target=' + values.target);
  }
}
