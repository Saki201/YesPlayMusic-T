/**
 * 将 src-tauri/android-src 中的原生保活服务与配置幂等注入到 `tauri android init` 生成的
 * `src-tauri/gen/android` 工程中，保持零手动修改生成目录、CI 与本地完全可复现。
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(__dirname, '..');
const androidSrcDir = path.join(rootDir, 'src-tauri', 'android-src');
const genAndroidDir = path.join(rootDir, 'src-tauri', 'gen', 'android');
const appMainDir = path.join(genAndroidDir, 'app', 'src', 'main');

if (!fs.existsSync(appMainDir)) {
  console.error(
    `[android-patch] 未找到 ${appMainDir}，请先运行 pnpm tauri android init --ci`
  );
  process.exit(1);
}

// 1. 递归定位 Tauri 生成的 MainActivity.kt，自动读取真实包名
function findMainActivity(dir) {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      const found = findMainActivity(full);
      if (found) return found;
    } else if (entry.isFile() && entry.name === 'MainActivity.kt') {
      return full;
    }
  }
  return null;
}

const javaDir = path.join(appMainDir, 'java');
const mainActivityPath = findMainActivity(javaDir);
if (!mainActivityPath) {
  console.error(`[android-patch] 未在 ${javaDir} 下找到 MainActivity.kt`);
  process.exit(1);
}
const origMainActivity = fs.readFileSync(mainActivityPath, 'utf8');
const pkgMatch = origMainActivity.match(/^\s*package\s+([\w.]+)/m);
if (!pkgMatch) {
  console.error('[android-patch] 无法解析 MainActivity.kt 的 package 声明');
  process.exit(1);
}
const pkgName = pkgMatch[1];
const ktTargetDir = path.dirname(mainActivityPath);
console.log(`[android-patch] 检测到 Android 包名: ${pkgName}`);

// 2. 写入 MainActivity.kt 与 MediaPlaybackService.kt
for (const ktFile of ['MainActivity.kt', 'MediaPlaybackService.kt']) {
  const src = fs
    .readFileSync(path.join(androidSrcDir, ktFile), 'utf8')
    .replaceAll('__YPM_PACKAGE__', pkgName);
  fs.writeFileSync(path.join(ktTargetDir, ktFile), src, 'utf8');
  console.log(`[android-patch] 已写入 ${path.join(ktTargetDir, ktFile)}`);
}

// 3. 写入 res/xml/network_security_config.xml 与通知栏小图标 res/drawable/ic_stat_music.xml
const xmlDir = path.join(appMainDir, 'res', 'xml');
fs.mkdirSync(xmlDir, { recursive: true });
fs.copyFileSync(
  path.join(androidSrcDir, 'network_security_config.xml'),
  path.join(xmlDir, 'network_security_config.xml')
);
console.log('[android-patch] 已写入 res/xml/network_security_config.xml');

const drawableDir = path.join(appMainDir, 'res', 'drawable');
fs.mkdirSync(drawableDir, { recursive: true });
fs.copyFileSync(
  path.join(androidSrcDir, 'ic_stat_music.xml'),
  path.join(drawableDir, 'ic_stat_music.xml')
);
console.log('[android-patch] 已写入 res/drawable/ic_stat_music.xml');

// 4. 补齐 app/build.gradle.kts 依赖（androidx.media:media:1.7.0）
const gradlePath = path.join(genAndroidDir, 'app', 'build.gradle.kts');
if (fs.existsSync(gradlePath)) {
  let gradle = fs.readFileSync(gradlePath, 'utf8');
  if (!gradle.includes('androidx.media:media:')) {
    gradle = gradle.replace(
      /dependencies\s*\{/,
      `dependencies {\n    implementation("androidx.media:media:1.7.0")`
    );
    fs.writeFileSync(gradlePath, gradle, 'utf8');
    console.log('[android-patch] 已向 app/build.gradle.kts 注入 androidx.media:media:1.7.0');
  }
}

// 5. 修补 AndroidManifest.xml：权限、cleartextTraffic、networkSecurityConfig 与 MediaPlaybackService
const manifestPath = path.join(appMainDir, 'AndroidManifest.xml');
let manifest = fs.readFileSync(manifestPath, 'utf8');

const requiredPermissions = [
  `<uses-permission android:name="android.permission.INTERNET" />`,
  `<uses-permission android:name="android.permission.FOREGROUND_SERVICE" />`,
  `<uses-permission android:name="android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK" />`,
  `<uses-permission android:name="android.permission.WAKE_LOCK" />`,
  `<uses-permission android:name="android.permission.POST_NOTIFICATIONS" />`,
  `<uses-permission android:name="android.permission.READ_MEDIA_AUDIO" />`,
  `<uses-permission android:name="android.permission.READ_EXTERNAL_STORAGE" android:maxSdkVersion="32" />`,
  `<uses-permission android:name="android.permission.WRITE_EXTERNAL_STORAGE" android:maxSdkVersion="28" />`,
];

const missingPerms = requiredPermissions.filter(line => {
  const nameMatch = line.match(/android:name="([^"]+)"/);
  return nameMatch && !manifest.includes(nameMatch[1]);
});
if (missingPerms.length > 0) {
  manifest = manifest.replace(
    /<application\b/,
    `${missingPerms.map(p => `    ${p}`).join('\n')}\n    <application`
  );
}

if (!manifest.includes('android:networkSecurityConfig=')) {
  manifest = manifest.replace(
    /<application\b/,
    `<application\n        android:networkSecurityConfig="@xml/network_security_config"`
  );
}
if (!manifest.includes('android:usesCleartextTraffic=')) {
  manifest = manifest.replace(
    /<application\b/,
    `<application\n        android:usesCleartextTraffic="true"`
  );
} else {
  manifest = manifest.replace(
    /android:usesCleartextTraffic="false"/g,
    'android:usesCleartextTraffic="true"'
  );
}

// 确保 launchMode="singleTask" 且 configChanges 含 orientation/screenSize 等，避免旋转屏幕或通知栏拉起重建 WebView 中断音乐
const requiredConfigChanges = [
  'orientation',
  'keyboardHidden',
  'keyboard',
  'screenSize',
  'locale',
  'smallestScreenSize',
  'screenLayout',
  'uiMode',
];
manifest = manifest.replace(/<activity\b[\s\S]*?>/g, tag => {
  if (!tag.includes('.MainActivity')) return tag;
  let updated = tag;
  if (/android:launchMode="[^"]*"/.test(updated)) {
    updated = updated.replace(
      /android:launchMode="[^"]*"/,
      'android:launchMode="singleTask"'
    );
  } else {
    updated = updated.replace(
      /<activity\b/,
      '<activity\n            android:launchMode="singleTask"'
    );
  }
  const ccMatch = updated.match(/android:configChanges="([^"]*)"/);
  if (ccMatch) {
    const existing = ccMatch[1]
      .split('|')
      .map(s => s.trim())
      .filter(Boolean);
    const merged = Array.from(new Set([...existing, ...requiredConfigChanges]));
    updated = updated.replace(
      /android:configChanges="[^"]*"/,
      `android:configChanges="${merged.join('|')}"`
    );
  } else {
    updated = updated.replace(
      /<activity\b/,
      `<activity\n            android:configChanges="${requiredConfigChanges.join('|')}"`
    );
  }
  return updated;
});

if (!manifest.includes('MediaPlaybackService')) {
  const serviceDecl = `        <service\n            android:name=".MediaPlaybackService"\n            android:exported="false"\n            android:foregroundServiceType="mediaPlayback" />\n    </application>`;
  manifest = manifest.replace('</application>', serviceDecl);
}

fs.writeFileSync(manifestPath, manifest, 'utf8');
console.log('[android-patch] 已完成 AndroidManifest.xml 补丁');
