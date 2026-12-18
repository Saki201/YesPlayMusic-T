import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const rootDir = path.resolve(__dirname, '..');

const pkg = JSON.parse(
  fs.readFileSync(path.join(rootDir, 'package.json'), 'utf8')
);
const version = pkg.version;

function parseTargetArg(argv) {
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--target' && argv[i + 1]) {
      return argv[i + 1].trim();
    }
    if (arg.startsWith('--target=')) {
      return arg.slice('--target='.length).trim();
    }
  }
  return String(process.env.TAURI_TARGET || '').trim();
}

function resolveArchLabel(targetTriple) {
  if (targetTriple) {
    if (targetTriple.startsWith('aarch64')) return 'arm64';
    if (targetTriple.startsWith('i686')) return 'x86';
    return 'x64';
  }
  return process.arch === 'arm64' ? 'arm64' : 'x64';
}

const targetTriple = parseTargetArg(process.argv.slice(2));
const archLabel = resolveArchLabel(targetTriple);
const releaseDir = targetTriple
  ? path.join(rootDir, 'src-tauri', 'target', targetTriple, 'release')
  : path.join(rootDir, 'src-tauri', 'target', 'release');

const exePath = path.join(releaseDir, 'yesplaymusic-t.exe');
if (!fs.existsSync(exePath)) {
  const buildHint = targetTriple
    ? `pnpm tauri build --target ${targetTriple}`
    : 'pnpm tauri:build';
  console.error(
    `[portable] 未找到 Release 可执行文件: ${exePath}\n请先运行 ${buildHint}`
  );
  process.exit(1);
}

// 同名基准程序会加载本地测试页。打包前核对实际二进制，避免误发旧构建。
const executable = fs.readFileSync(exePath);
if (
  executable.includes('YPM_BENCH_RENDER') ||
  executable.includes('webviewBuildUs')
) {
  throw new Error('检测到 audio-benchmark 基准程序，请重新构建正式客户端');
}

const outBase = path.join(releaseDir, 'bundle', 'portable');
const folderName = `YesPlayMusic-T_${version}_${archLabel}-portable`;
const stageDir = path.join(outBase, folderName);
const zipPath = path.join(outBase, `${folderName}.zip`);

fs.rmSync(stageDir, { recursive: true, force: true });
fs.rmSync(zipPath, { force: true });
fs.mkdirSync(stageDir, { recursive: true });

fs.writeFileSync(path.join(stageDir, 'yesplaymusic-t.exe'), executable);
fs.cpSync(
  path.join(rootDir, 'src-tauri', 'icons', 'taskbar'),
  path.join(stageDir, 'icons', 'taskbar'),
  { recursive: true }
);
fs.writeFileSync(
  path.join(stageDir, 'portable.flag'),
  `YesPlayMusic-T v${version} portable mode marker\r\n`,
  'utf8'
);

const readmeText = [
  `YesPlayMusic-T v${version} Windows ${archLabel} 便携绿色版`,
  '================================================',
  '',
  '使用说明：',
  '1. 将整个文件夹解压到任意有写入权限的目录（避免放在 Program Files 等需管理员权限的目录）。',
  '2. 双击 yesplaymusic-t.exe 即可直接运行，无需安装。',
  '3. 因同目录存在 portable.flag 标记文件，所有设置（settings.json）、本地曲库索引、',
  '   自定义背景图片与 WebView2 登录态/缓存都会自动保存在本目录的 data\\ 文件夹内，',
  '   不会污染系统 %APPDATA% 目录。',
  '4. 后续升级时，将新版解压到原便携版目录并覆盖同名文件，保留 data\\ 即可继承配置与登录态。',
  '',
].join('\r\n');
fs.writeFileSync(
  path.join(stageDir, 'README-便携版说明.txt'),
  readmeText,
  'utf8'
);

// 调用 Windows 内置 PowerShell Compress-Archive 打包 .zip
execFileSync(
  'powershell.exe',
  [
    '-NoProfile',
    '-NonInteractive',
    '-Command',
    `Compress-Archive -Path '${stageDir.replace(/'/g, "''")}' -DestinationPath '${zipPath.replace(/'/g, "''")}' -CompressionLevel Optimal -Force`,
  ],
  { stdio: 'inherit' }
);

// 清理临时 staging 目录，保留最终 .zip
fs.rmSync(stageDir, { recursive: true, force: true });

const stat = fs.statSync(zipPath);
const mb = (stat.size / (1024 * 1024)).toFixed(2);
console.log(`[portable] 已生成便携版压缩包: ${zipPath} (${mb} MB)`);
