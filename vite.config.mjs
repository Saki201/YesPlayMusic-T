import { defineConfig, loadEnv } from 'vite';
import vue from '@vitejs/plugin-vue';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const tauriConf = JSON.parse(
  fs.readFileSync(
    path.resolve(__dirname, 'src-tauri/tauri.conf.json'),
    'utf-8'
  )
);

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd(), '');
  const isTauri = Boolean(process.env.TAURI_BUILD);
  const isAndroid =
    process.env.TAURI_ENV_PLATFORM === 'android' ||
    Boolean(process.env.TAURI_ANDROID);
  const devPort = isTauri
    ? Number(new URL(tauriConf.build.devUrl).port)
    : Number(env.DEV_SERVER_PORT || 8080);

  return {
    plugins: [vue()],
    resolve: {
      alias: {
        '@': path.resolve(__dirname, 'src'),
        electron: path.resolve(__dirname, 'src/utils/electronStub.js'),
      },
      extensions: ['.mjs', '.js', '.ts', '.jsx', '.tsx', '.json', '.vue'],
    },
    define: {
      'process.env.IS_ELECTRON': JSON.stringify(isTauri),
      'process.env.IS_TAURI': JSON.stringify(isTauri),
      'process.env.IS_ANDROID': JSON.stringify(isAndroid),
      'process.env.NODE_ENV': JSON.stringify(
        mode === 'production' ? 'production' : 'development'
      ),
      'process.env.BASE_URL': JSON.stringify('/'),
      'process.env.IS_TEST': JSON.stringify(false),
      'process.env.WEBPACK_DEV_SERVER_URL': JSON.stringify(''),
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
      'process.platform': JSON.stringify(isAndroid ? 'android' : 'win32'),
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
      host: '127.0.0.1',
      port: devPort,
      strictPort: isTauri,
      proxy: {
        '/api': isTauri
          ? {
              target: 'http://127.0.0.1:27232',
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
                target: 'http://127.0.0.1:27232',
                changeOrigin: true,
              },
              '/audio-proxy': {
                target: 'http://127.0.0.1:27232',
                changeOrigin: true,
              },
              '/scrobble-eapi': {
                target: 'http://127.0.0.1:27232',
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
        output: {
          manualChunks: {
            vendor: [
              'vue',
              'vue-router',
              'vuex',
              'vue-i18n',
              'axios',
              'dexie',
              'howler',
              'dayjs',
            ],
          },
        },
      },
    },
  };
});
