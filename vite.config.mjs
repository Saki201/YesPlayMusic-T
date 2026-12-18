import { defineConfig, loadEnv } from 'vite';
import vue from '@vitejs/plugin-vue';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  INDEX_HTML_ENTRY,
  OSD_HTML_ENTRY,
  OSD_PUBLIC_PATH,
  isTruthyEnv,
  resolveTargetFromEnv,
  verifyOsdSource,
  verifyOsdBuildArtifacts,
} from './scripts/verify-osd-build.mjs';
import { createModuleBoundaryPlugin } from './scripts/check-module-boundaries.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const tauriConf = JSON.parse(
  fs.readFileSync(path.resolve(__dirname, 'src-tauri/tauri.conf.json'), 'utf-8')
);

export function resolveBuildTarget(env = process.env) {
  const isTauri = isTruthyEnv(env.TAURI_BUILD);
  return { isTauri, isAndroid: resolveTargetFromEnv(env) === 'android' };
}

export function resolveHtmlInputs({
  rootDir = __dirname,
  isAndroid = false,
} = {}) {
  const inputs = {
    index: path.resolve(rootDir, INDEX_HTML_ENTRY),
  };
  if (!isAndroid) {
    inputs['osd-lyrics'] = path.resolve(rootDir, OSD_HTML_ENTRY);
  }
  return inputs;
}

function createOsdEntryGuardPlugin({ isAndroid }) {
  let config;
  return {
    name: 'ypm-osd-entry-guard',
    enforce: 'post',
    configResolved(resolved) {
      config = resolved;
      verifyOsdSource({
        rootDir: config.root,
        publicDir: config.publicDir,
        requireOsd: !isAndroid,
      });
    },
    configureServer(server) {
      if (!isAndroid) return;
      server.middlewares.use((req, res, next) => {
        const pathname = (req.url || '')
          .split(/[?#]/, 1)[0]
          .replace(/^\/+/, '/');
        if (pathname === OSD_PUBLIC_PATH) {
          res.statusCode = 404;
          res.setHeader('Content-Type', 'text/plain; charset=utf-8');
          res.end('OSD lyrics entry is disabled on Android target');
          return;
        }
        next();
      });
    },
    writeBundle(outputOptions) {
      if (config.build.ssr) return;
      const distDir = path.resolve(
        config.root,
        outputOptions.dir || config.build.outDir
      );
      verifyOsdBuildArtifacts({
        distDir,
        target: isAndroid ? 'android' : 'desktop',
      });
    },
  };
}

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd(), '');
  const { isTauri, isAndroid } = resolveBuildTarget(process.env);
  const devUrl = new URL(tauriConf.build.devUrl);
  const localServerOrigin = new URL(tauriConf.build.frontendDist).origin;
  const devHost = isTauri ? devUrl.hostname : '127.0.0.1';
  const devPort = isTauri
    ? Number(devUrl.port || (devUrl.protocol === 'https:' ? 443 : 80))
    : Number(env.DEV_SERVER_PORT || 8080);

  return {
    base: '/',
    plugins: [
      vue(),
      createModuleBoundaryPlugin(),
      createOsdEntryGuardPlugin({ isAndroid }),
    ],
    resolve: {
      alias: [
        {
          find: '@/shells/activeShell',
          replacement: path.resolve(
            __dirname,
            isAndroid
              ? 'src/shells/mobileShell.js'
              : 'src/shells/desktopShell.js'
          ),
        },
        {
          find: '@',
          replacement: path.resolve(__dirname, 'src'),
        },
      ],
      extensions: ['.mjs', '.js', '.ts', '.jsx', '.tsx', '.json', '.vue'],
    },
    define: {
      'process.env.IS_ELECTRON': JSON.stringify(isTauri),
      'process.env.IS_TAURI': JSON.stringify(isTauri),
      'process.env.IS_ANDROID': JSON.stringify(isAndroid),
      'process.env.NODE_ENV': JSON.stringify(
        mode === 'production' ? 'production' : 'development'
      ),
      'process.env.VUE_APP_NETEASE_API_URL': JSON.stringify(
        env.VUE_APP_NETEASE_API_URL || ''
      ),
      'process.env.VUE_APP_ELECTRON_API_URL': JSON.stringify(
        env.VUE_APP_ELECTRON_API_URL || ''
      ),
      'process.env.VUE_APP_ELECTRON_API_URL_DEV': JSON.stringify(
        env.VUE_APP_ELECTRON_API_URL_DEV || ''
      ),
      'process.env.VUE_APP_LASTFM_API_KEY': JSON.stringify(
        env.VUE_APP_LASTFM_API_KEY || ''
      ),
      'process.env.VUE_APP_LASTFM_API_SHARED_SECRET': JSON.stringify(
        env.VUE_APP_LASTFM_API_SHARED_SECRET || ''
      ),
      'process.env.VUE_APP_REAL_IP': JSON.stringify(env.VUE_APP_REAL_IP || ''),
      ...(mode === 'test'
        ? {}
        : {
            'process.platform': JSON.stringify(isAndroid ? 'android' : 'win32'),
          }),
      __VUE_OPTIONS_API__: true,
      __VUE_PROD_DEVTOOLS__: false,
      __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: false,
      __VUE_I18N_FULL_INSTALL__: true,
      __VUE_I18N_LEGACY_API__: true,
      __INTLIFY_PROD_DEVTOOLS__: false,
    },
    css: {
      preprocessorOptions: {
        scss: {
          api: 'modern-compiler',
          silenceDeprecations: ['legacy-js-api'],
        },
      },
    },
    server: {
      host: devHost,
      port: devPort,
      strictPort: isTauri,
      warmup: {
        clientFiles: ['./src/main.js', './src/App.vue'],
      },
      proxy: {
        '/api': isTauri
          ? {
              target: localServerOrigin,
              changeOrigin: true,
            }
          : {
              target: 'http://localhost:3000',
              changeOrigin: true,
              rewrite: p => p.replace(/^\/api/, ''),
            },
        ...(isTauri
          ? {
              '/local': {
                target: localServerOrigin,
                changeOrigin: true,
              },
              '/audio-proxy': {
                target: localServerOrigin,
                changeOrigin: true,
              },
            }
          : {}),
      },
    },
    build: {
      outDir: 'dist',
      emptyOutDir: true,
      sourcemap: false,
      target: 'es2020',
      rollupOptions: {
        input: resolveHtmlInputs({ rootDir: __dirname, isAndroid }),
        output: {
          manualChunks: {
            vendor: ['vue', 'vue-router', 'vuex', 'vue-i18n', 'dexie'],
          },
        },
      },
    },
  };
});
