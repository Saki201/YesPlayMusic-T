import fs from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { fileURLToPath } from 'node:url';
import { parse as parseSfc } from 'vue/compiler-sfc';
import { parseAst } from 'rollup/parseAst';

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
export const DEFAULT_ROOT_DIR = path.resolve(SCRIPT_DIR, '..');

const SOURCE_EXTENSIONS = new Set(['.js', '.mjs', '.cjs', '.vue']);
const RESOLVE_EXTENSIONS = [
  '.mjs',
  '.js',
  '.ts',
  '.jsx',
  '.tsx',
  '.json',
  '.vue',
];
const IGNORED_DIRS = new Set([
  'node_modules',
  'dist',
  '.git',
  'src-tauri',
  'releases',
  'build',
  '.omc',
  '.claude',
  '.vs',
]);

const EXPERIMENT_OR_BENCHMARK_PATH_RE =
  /(?:^|\/)(?:scripts\/|experiments?\/|benchmarks?\/|[^/]*(?:[-.]benchmark|[-.]experiment|[-.]bench)\.[^/]+$)/i;
const TEST_FILE_RE = /(?:^|\/)(?:__tests__\/|[^/]+\.(?:test|spec)\.[^/]+$)/i;
const PLAYBACK_DOMAIN_RE = /^src\/playback\//;
const UI_OR_SHELL_RE =
  /^(?:src\/(?:views|components|router|shells)\/|src\/(?:App\.vue|main\.[a-z]+)$)/;
const PLAYER_FACADE_RE = /^src\/utils\/Player(?:\.[a-z]+)?$/i;

export function toPosixPath(filePath) {
  return String(filePath || '').replace(/\\/g, '/');
}

export function normalizeRelativePath(rootDir, targetPath) {
  const absTarget = path.isAbsolute(targetPath)
    ? targetPath
    : path.resolve(rootDir, targetPath);
  const rel = toPosixPath(path.relative(rootDir, absTarget));
  return rel.replace(/^\.\//, '');
}

export function isTestFile(relPath) {
  return TEST_FILE_RE.test(toPosixPath(relPath));
}

export function isExperimentOrBenchmarkPath(relPath) {
  return EXPERIMENT_OR_BENCHMARK_PATH_RE.test(toPosixPath(relPath));
}

export function createDefaultAliases(rootDir) {
  return [
    {
      find: '@/shells/activeShell',
      replacement: path.resolve(rootDir, 'src/shells/desktopShell.js'),
    },
    {
      find: '@',
      replacement: path.resolve(rootDir, 'src'),
    },
  ];
}

export const DEFAULT_BOUNDARY_RULES = [
  {
    id: 'playback-no-ui-or-facade',
    description: '播放域不得逆向依赖 UI 视图/组件/路由/壳层或 Player facade',
    matchImporter: importer =>
      PLAYBACK_DOMAIN_RE.test(importer) && !isTestFile(importer),
    isForbiddenTarget: resolved =>
      UI_OR_SHELL_RE.test(resolved) || PLAYER_FACADE_RE.test(resolved),
    formatMessage: ({ importer, resolved }) =>
      `播放域模块 ${importer} 禁止逆向依赖 ${resolved}`,
  },
  {
    id: 'app-no-experiment-or-benchmark',
    description: '普通发行源码不得引入实验脚本、基准脚本、构建脚本或测试模块',
    matchImporter: importer =>
      importer.startsWith('src/') && !isTestFile(importer),
    isForbiddenTarget: resolved =>
      isExperimentOrBenchmarkPath(resolved) || isTestFile(resolved),
    formatMessage: ({ importer, resolved }) =>
      `普通发行源码 ${importer} 禁止引入非发行模块 ${resolved}`,
  },
];

function stripQueryAndHash(specifier) {
  return String(specifier || '').split(/[?#]/, 1)[0];
}

function buildLineStarts(text) {
  const starts = [0];
  for (let index = 0; index < text.length; index += 1) {
    if (text.charCodeAt(index) === 10) {
      starts.push(index + 1);
    }
  }
  return starts;
}

function offsetToLineColumn(lineStarts, offset) {
  let low = 0;
  let high = lineStarts.length - 1;
  while (low <= high) {
    const mid = (low + high) >> 1;
    if (lineStarts[mid] <= offset) {
      low = mid + 1;
    } else {
      high = mid - 1;
    }
  }
  const lineIndex = Math.max(0, high);
  return {
    line: lineIndex + 1,
    column: offset - lineStarts[lineIndex] + 1,
  };
}

function extractStaticString(node) {
  if (!node) return null;
  if (node.type === 'Literal' && typeof node.value === 'string') {
    return node.value;
  }
  if (
    node.type === 'TemplateLiteral' &&
    Array.isArray(node.expressions) &&
    node.expressions.length === 0 &&
    Array.isArray(node.quasis) &&
    node.quasis.length === 1
  ) {
    return node.quasis[0].value.cooked ?? node.quasis[0].value.raw ?? null;
  }
  return null;
}

function walkAst(node, visitor) {
  if (!node || typeof node !== 'object') return;
  visitor(node);
  for (const key of Object.keys(node)) {
    if (key === 'start' || key === 'end' || key === 'loc' || key === 'range') {
      continue;
    }
    const value = node[key];
    if (Array.isArray(value)) {
      for (const item of value) {
        if (item && typeof item.type === 'string') {
          walkAst(item, visitor);
        }
      }
    } else if (value && typeof value.type === 'string') {
      walkAst(value, visitor);
    }
  }
}

export function extractModuleSpecifiersFromJs(
  code,
  { lineOffset = 0, columnOffset = 0 } = {}
) {
  const ast = parseAst(code, { allowReturnOutsideFunction: false });
  const lineStarts = buildLineStarts(code);
  const references = [];

  const pushRef = (kind, specifier, offset) => {
    if (!specifier) return;
    const pos = offsetToLineColumn(lineStarts, offset);
    references.push({
      kind,
      specifier,
      line: pos.line + lineOffset,
      column: pos.line === 1 ? pos.column + columnOffset : pos.column,
    });
  };

  walkAst(ast, node => {
    if (node.type === 'ImportDeclaration') {
      const specifier = extractStaticString(node.source);
      pushRef('import', specifier, node.source?.start ?? node.start ?? 0);
      return;
    }
    if (
      (node.type === 'ExportNamedDeclaration' ||
        node.type === 'ExportAllDeclaration') &&
      node.source
    ) {
      const specifier = extractStaticString(node.source);
      pushRef('re-export', specifier, node.source.start ?? node.start ?? 0);
      return;
    }
    if (node.type === 'ImportExpression') {
      const specifier = extractStaticString(node.source);
      pushRef(
        'dynamic-import',
        specifier,
        node.source?.start ?? node.start ?? 0
      );
      return;
    }
    if (
      node.type === 'CallExpression' &&
      node.callee?.type === 'Identifier' &&
      node.callee.name === 'require' &&
      Array.isArray(node.arguments) &&
      node.arguments.length >= 1
    ) {
      const specifier = extractStaticString(node.arguments[0]);
      pushRef(
        'require',
        specifier,
        node.arguments[0]?.start ?? node.start ?? 0
      );
    }
  });

  return references;
}

export function extractModuleSpecifiers(filePath, content) {
  const ext = path.extname(filePath).toLowerCase();
  if (ext === '.vue') {
    const { descriptor } = parseSfc(content, { filename: filePath });
    const references = [];
    for (const block of [descriptor.script, descriptor.scriptSetup]) {
      if (!block || !block.content) continue;
      const startLine = (block.loc?.start?.line || 1) - 1;
      const startColumn = (block.loc?.start?.column || 1) - 1;
      references.push(
        ...extractModuleSpecifiersFromJs(block.content, {
          lineOffset: startLine,
          columnOffset: startColumn,
        })
      );
    }
    return references;
  }
  return extractModuleSpecifiersFromJs(content);
}

function tryResolveExistingFile(candidatePath) {
  const stat = fs.statSync(candidatePath, { throwIfNoEntry: false });
  if (stat?.isFile()) {
    return candidatePath;
  }
  for (const ext of RESOLVE_EXTENSIONS) {
    const withExt = `${candidatePath}${ext}`;
    if (fs.statSync(withExt, { throwIfNoEntry: false })?.isFile()) {
      return withExt;
    }
  }
  if (stat?.isDirectory()) {
    for (const ext of RESOLVE_EXTENSIONS) {
      const indexFile = path.join(candidatePath, `index${ext}`);
      if (fs.statSync(indexFile, { throwIfNoEntry: false })?.isFile()) {
        return indexFile;
      }
    }
  }
  return candidatePath;
}

export function resolveImportTarget(
  specifier,
  importerAbsPath,
  { rootDir, aliases }
) {
  const cleaned = stripQueryAndHash(specifier).trim();
  if (!cleaned) return null;

  let candidateAbs = null;

  for (const alias of aliases) {
    if (cleaned === alias.find) {
      candidateAbs = alias.replacement;
      break;
    }
    const prefix = alias.find.endsWith('/') ? alias.find : `${alias.find}/`;
    if (cleaned.startsWith(prefix)) {
      candidateAbs = path.resolve(
        alias.replacement,
        cleaned.slice(prefix.length)
      );
      break;
    }
  }

  if (!candidateAbs) {
    if (cleaned.startsWith('./') || cleaned.startsWith('../')) {
      candidateAbs = path.resolve(path.dirname(importerAbsPath), cleaned);
    } else if (cleaned.startsWith('/')) {
      candidateAbs = path.resolve(rootDir, cleaned.slice(1));
    } else {
      return null;
    }
  }

  const resolvedAbs = tryResolveExistingFile(candidateAbs);
  return normalizeRelativePath(rootDir, resolvedAbs);
}

function collectSourceFiles(dirPath, result = []) {
  if (!fs.existsSync(dirPath)) return result;
  const entries = fs.readdirSync(dirPath, { withFileTypes: true });
  for (const entry of entries) {
    if (entry.isDirectory()) {
      if (IGNORED_DIRS.has(entry.name)) continue;
      collectSourceFiles(path.join(dirPath, entry.name), result);
      continue;
    }
    if (!entry.isFile()) continue;
    const ext = path.extname(entry.name).toLowerCase();
    if (SOURCE_EXTENSIONS.has(ext)) {
      result.push(path.join(dirPath, entry.name));
    }
  }
  return result;
}

export function checkSourceBoundaries({
  rootDir = DEFAULT_ROOT_DIR,
  sourceDirs = ['src'],
  aliases = createDefaultAliases(rootDir),
  rules = DEFAULT_BOUNDARY_RULES,
} = {}) {
  const violations = [];
  const files = [];

  for (const dir of sourceDirs) {
    collectSourceFiles(path.resolve(rootDir, dir), files);
  }
  files.sort();

  for (const fileAbsPath of files) {
    const importer = normalizeRelativePath(rootDir, fileAbsPath);
    const activeRules = rules.filter(rule => rule.matchImporter(importer));
    if (activeRules.length === 0) continue;

    const content = fs.readFileSync(fileAbsPath, 'utf-8');
    const references = extractModuleSpecifiers(fileAbsPath, content);

    for (const ref of references) {
      const resolved = resolveImportTarget(ref.specifier, fileAbsPath, {
        rootDir,
        aliases,
      });
      if (!resolved) continue;

      for (const rule of activeRules) {
        if (!rule.isForbiddenTarget(resolved, { importer, ref })) continue;
        violations.push({
          ruleId: rule.id,
          kind: ref.kind,
          importer,
          line: ref.line,
          column: ref.column,
          specifier: ref.specifier,
          resolved,
          message: rule.formatMessage({ importer, resolved, ref }),
        });
      }
    }
  }

  return {
    ok: violations.length === 0,
    checkedFiles: files.length,
    violations,
  };
}

export function checkBundleModuleGraph({
  rootDir = DEFAULT_ROOT_DIR,
  bundle = null,
  moduleIds = null,
  isForbiddenModule = relPath =>
    isExperimentOrBenchmarkPath(relPath) || isTestFile(relPath),
} = {}) {
  const violations = [];
  const seen = new Set();

  const inspectModuleId = (rawId, chunkName) => {
    if (!rawId || typeof rawId !== 'string') return;
    if (rawId.startsWith('\0')) return;
    const cleaned = stripQueryAndHash(rawId);
    if (!cleaned) return;
    const rel = normalizeRelativePath(rootDir, cleaned);
    if (rel.startsWith('node_modules/') || rel.includes('/node_modules/'))
      return;
    if (!isForbiddenModule(rel)) return;

    const dedupeKey = `${chunkName || ''}::${rel}`;
    if (seen.has(dedupeKey)) return;
    seen.add(dedupeKey);

    violations.push({
      ruleId: 'bundle-no-experiment-or-benchmark',
      kind: 'bundle-module',
      importer: chunkName || '<bundle>',
      line: null,
      column: null,
      specifier: rawId,
      resolved: rel,
      message: `普通发行构建产物 ${chunkName || '<bundle>'} 不得包含非发行模块 ${rel}`,
    });
  };

  if (bundle && typeof bundle === 'object') {
    for (const [fileName, output] of Object.entries(bundle)) {
      if (!output || output.type !== 'chunk') continue;
      if (output.facadeModuleId) {
        inspectModuleId(output.facadeModuleId, fileName);
      }
      if (Array.isArray(output.moduleIds)) {
        for (const id of output.moduleIds) {
          inspectModuleId(id, fileName);
        }
      } else if (output.modules && typeof output.modules === 'object') {
        for (const id of Object.keys(output.modules)) {
          inspectModuleId(id, fileName);
        }
      }
    }
  }

  if (Array.isArray(moduleIds)) {
    for (const id of moduleIds) {
      inspectModuleId(id, '<module-graph>');
    }
  }

  return {
    ok: violations.length === 0,
    violations,
  };
}

export function formatViolations(violations) {
  return violations
    .map(item => {
      const location =
        item.line != null
          ? `${item.importer}:${item.line}:${item.column ?? 1}`
          : item.importer;
      return `${location} [${item.ruleId}] (${item.kind}) ${item.specifier} -> ${item.resolved}: ${item.message}`;
    })
    .join('\n');
}

export function createModuleBoundaryPlugin({
  checkSourceOnBuild = true,
  sourceDirs = ['src'],
  rules = DEFAULT_BOUNDARY_RULES,
  isForbiddenModule,
} = {}) {
  let rootDir = DEFAULT_ROOT_DIR;
  let isSsr = false;

  return {
    name: 'ypm-module-boundary-guard',
    apply: 'build',
    enforce: 'post',
    configResolved(config) {
      rootDir = config.root || DEFAULT_ROOT_DIR;
      isSsr = Boolean(config.build?.ssr);
    },
    buildStart() {
      if (!checkSourceOnBuild || isSsr) return;
      const result = checkSourceBoundaries({ rootDir, sourceDirs, rules });
      if (!result.ok) {
        throw new Error(
          `模块依赖边界检查失败（${result.violations.length} 处违规）：\n${formatViolations(result.violations)}`
        );
      }
    },
    generateBundle(_outputOptions, bundle) {
      if (isSsr) return;
      const result = checkBundleModuleGraph({
        rootDir,
        bundle,
        ...(isForbiddenModule ? { isForbiddenModule } : {}),
      });
      if (!result.ok) {
        throw new Error(
          `普通发行构建产物模块图检查失败（${result.violations.length} 处违规）：\n${formatViolations(result.violations)}`
        );
      }
    },
  };
}

function runCli(argv = process.argv.slice(2)) {
  const { values } = parseArgs({
    args: argv,
    options: {
      root: { type: 'string' },
      json: { type: 'boolean', default: false },
      help: { type: 'boolean', short: 'h', default: false },
    },
    strict: true,
  });

  if (values.help) {
    console.log(
      '用法: node scripts/check-module-boundaries.mjs [--root <dir>] [--json]'
    );
    return 0;
  }

  const rootDir = values.root ? path.resolve(values.root) : DEFAULT_ROOT_DIR;
  const result = checkSourceBoundaries({ rootDir });

  if (values.json) {
    console.log(JSON.stringify(result, null, 2));
  } else if (result.ok) {
    console.log(
      `模块依赖边界检查通过（已扫描 ${result.checkedFiles} 个源码文件，0 处违规）。`
    );
  } else {
    console.error(
      `模块依赖边界检查失败（${result.violations.length} 处违规）：\n${formatViolations(result.violations)}`
    );
  }

  return result.ok ? 0 : 1;
}

const isMainEntry =
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isMainEntry) {
  process.exitCode = runCli();
}
