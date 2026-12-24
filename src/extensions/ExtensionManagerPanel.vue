<template>
  <section class="settings-section ext-panel">
    <div class="ext-header">
      <div>
        <div class="ext-panel-title">插件与外观</div>
        <p class="ext-subtitle">
          整套主题可更换当前平台的导航、页面布局、配色和播放界面。也可以单独选择下方的组件。
        </p>
      </div>
      <div class="ext-header-actions">
        <button
          type="button"
          class="ext-btn ext-btn-primary"
          @click="onImportClick"
        >
          导入 .ypmplugin
        </button>
        <button
          type="button"
          class="ext-btn ext-restore"
          @click="onRestoreDefaults"
        >
          恢复默认界面
        </button>
        <input
          ref="fileInput"
          type="file"
          accept=".ypmplugin,.zip"
          class="ext-hidden-input"
          @change="onWebFileSelected"
        />
      </div>
    </div>

    <label v-if="hasGlass" class="ext-header glass-quality">
      玻璃效果
      <select
        :value="displayQuality"
        @change="setGlassQuality($event.target.value)"
      >
        <option value="theme">跟随主题</option>
        <option value="off">关闭</option>
        <option value="standard">标准 · 毛玻璃</option>
        <option v-if="platform === 'desktop'" value="high"
          >高 · 玻璃折射</option
        >
      </select>
    </label>
    <!-- 安全模式与隔离横幅 -->
    <div
      class="ext-banner"
      :class="{
        'is-warning': extState.safeMode || extState.quarantined.length > 0,
      }"
    >
      <div class="ext-banner-info">
        <div class="ext-banner-title">
          {{
            extState.safeMode
              ? '安全模式已启用（外部扩展点已暂停）'
              : '运行正常 · 宿主保护已开启'
          }}
        </div>
        <div class="ext-banner-desc">
          <template v-if="extState.quarantined.length > 0">
            检测到上次启动异常，已自动隔离：{{
              extState.quarantined.join('、')
            }}。可在此禁用、卸载或关闭安全模式。
          </template>
          <template v-else-if="extState.safeMode">
            当前所有播放页、底栏与主题均强制回退内置默认，不影响音乐播放与队列。
          </template>
          <template v-else>
            {{
              extState.runtimeCapabilities.available
                ? '桌面与移动端槽位独立管理，任一插件异常将即时回退内置默认界面。'
                : '当前平台提供声明式界面与主题，脚本与策略运行时不可用。'
            }}
          </template>
        </div>
      </div>
      <div class="ext-banner-switches">
        <label class="ext-switch" aria-label="切换脚本与策略运行时">
          <input
            type="checkbox"
            :checked="
              extState.scriptsEnabled && extState.runtimeCapabilities.available
            "
            :disabled="
              extState.safeMode || !extState.runtimeCapabilities.available
            "
            :title="
              extState.runtimeCapabilities.available
                ? ''
                : '当前平台未提供隔离脚本运行时'
            "
            @change="onToggleScripts($event.target.checked)"
          />
          <span class="ext-switch-track" />
          <span class="ext-switch-label">脚本与策略</span>
        </label>
        <label class="ext-switch" aria-label="切换安全模式">
          <input
            type="checkbox"
            :checked="extState.safeMode"
            @change="onToggleSafeMode($event.target.checked)"
          />
          <span class="ext-switch-track" />
          <span class="ext-switch-label">安全模式</span>
        </label>
      </div>
    </div>

    <div v-if="feedback" class="ext-feedback" :class="`is-${feedback.kind}`">
      <span>{{ feedback.text }}</span>
      <button type="button" class="ext-link-btn" @click="feedback = null">
        关闭
      </button>
    </div>

    <!-- 当前平台槽位分配 -->
    <div class="ext-block">
      <div class="ext-block-head">
        <h4>当前平台槽位（{{ platformLabel }}）</h4>
        <span class="ext-chip">作用域严格隔离</span>
      </div>
      <div class="ext-slot-list">
        <div v-for="slot in slots" :key="slot.id" class="ext-slot-row">
          <div class="ext-slot-meta">
            <div class="ext-slot-title">
              <span>{{ slot.label }}</span>
              <code class="ext-code">{{ slot.id }}</code>
            </div>
            <div class="ext-slot-desc">{{ slot.desc }}</div>
            <div v-if="slotError(slot.id)" class="ext-slot-alert">
              已自动回退默认：{{ slotError(slot.id).message }}
            </div>
          </div>
          <div class="ext-slot-ctrl">
            <select
              class="ext-select"
              :value="selectedFor(slot.id)"
              :disabled="extState.safeMode"
              :aria-label="`选择${slot.label}实现`"
              @change="onSelectSlot(slot.id, $event.target.value)"
            >
              <option value="builtin">内置默认</option>
              <option
                v-for="pkg in candidatesFor(slot.id)"
                :key="pkg.id"
                :value="pkg.id"
                :disabled="!pkg.enabled"
              >
                {{ pkg.name }}{{ pkg.enabled ? '' : '（未启用）' }}
              </option>
            </select>
          </div>
        </div>
      </div>
    </div>

    <!-- 已安装插件列表 -->
    <div class="ext-block">
      <div class="ext-block-head">
        <h4>已安装扩展（{{ extState.packages.length }}）</h4>
      </div>
      <div class="ext-pkg-list">
        <article
          v-for="pkg in extState.packages"
          :key="pkg.id"
          class="ext-pkg-card"
          :class="{
            'is-enabled': pkg.enabled,
            'is-quarantined': pkg.quarantined,
          }"
        >
          <div class="ext-pkg-top">
            <div class="ext-pkg-title-group">
              <div class="ext-pkg-name">
                <span>{{ pkg.name }}</span>
                <span class="ext-ver">v{{ pkg.version }}</span>
                <span v-if="pkg.builtin" class="ext-tag">内置验证</span>
                <span v-if="pkg.entry?.worker" class="ext-tag">受控脚本</span>
                <span v-if="pkg.quarantined" class="ext-tag is-danger">
                  已隔离
                </span>
                <span
                  v-else-if="pkg.pendingPermissionReview"
                  class="ext-tag is-warn"
                >
                  待重新确认权限
                </span>
              </div>
              <div class="ext-pkg-sub">
                <code class="ext-code">{{ pkg.id }}</code>
                <span v-if="pkg.publisher">· {{ pkg.publisher }}</span>
                <span v-if="pkg.sha256 && pkg.sha256 !== 'builtin'">
                  · SHA-256 {{ pkg.sha256.slice(0, 12) }}
                </span>
              </div>
            </div>
            <label class="ext-switch" :aria-label="`启停 ${pkg.name}`">
              <input
                type="checkbox"
                :checked="pkg.enabled"
                :disabled="!pkg.builtin && pkg.runnable === false"
                @change="onTogglePlugin(pkg, $event.target.checked)"
              />
              <span class="ext-switch-track" />
              <span class="ext-switch-label">
                {{ pkg.enabled ? '已启用' : '已停用' }}
              </span>
            </label>
          </div>

          <div
            v-if="!pkg.builtin && pkg.runnable === false"
            class="ext-slot-alert"
          >
            当前宿主无法运行此插件，已阻止启用及界面贡献：
            {{ (pkg.unsupportedCapabilities || []).join('、') }}
          </div>
          <div
            v-if="pkg.unsupportedOptionalPermissions?.length"
            class="ext-slot-alert"
          >
            以下可选权限当前不可用，不会授予：
            {{ pkg.unsupportedOptionalPermissions.join('、') }}
          </div>

          <p v-if="pkg.description" class="ext-pkg-desc">
            {{ pkg.description }}
          </p>

          <div class="ext-chip-row">
            <span
              v-for="(c, i) in uniqueSlots(pkg)"
              :key="'s-' + i"
              class="ext-chip"
            >
              槽位：{{ c }}
            </span>
            <span
              v-for="perm in pkg.permissions"
              :key="'p-' + perm"
              class="ext-chip"
              :class="{
                'is-granted': pkg.grantedPermissions.includes(perm),
                'is-revoked': pkg.revokedPermissions.includes(perm),
              }"
            >
              {{ permissionLabel(perm) }}
            </span>
          </div>

          <div v-if="!pkg.builtin || hasTheme(pkg)" class="ext-pkg-footer">
            <button
              v-if="hasTheme(pkg)"
              type="button"
              class="ext-btn ext-btn-sm ext-btn-primary"
              :disabled="
                busy ||
                extState.safeMode ||
                pkg.quarantined ||
                pkg.runnable === false ||
                pkg.pendingPermissionReview
              "
              @click="applyTheme(pkg)"
            >
              应用整套主题
            </button>
            <button
              v-if="!pkg.builtin"
              type="button"
              class="ext-btn ext-btn-sm"
              @click="openPermModal(pkg)"
            >
              管理权限
            </button>
            <button
              v-if="!pkg.builtin"
              type="button"
              class="ext-btn ext-btn-sm ext-btn-danger"
              @click="openUninstallModal(pkg)"
            >
              卸载
            </button>
          </div>
        </article>
      </div>
    </div>

    <!-- 本地导入与权限确认弹窗 -->
    <Teleport to="body">
      <div
        v-if="preview"
        class="ext-modal-backdrop"
        role="dialog"
        aria-modal="true"
        aria-label="插件导入与权限确认"
        @click.self="preview = null"
      >
        <div class="ext-modal">
          <h4>
            {{ preview.isUpdate ? '更新插件并核对权限' : '导入本地插件包' }}
          </h4>
          <div class="ext-modal-meta">
            <div class="ext-modal-title-row">
              <strong>{{ preview.manifest.name }}</strong>
              <span class="ext-ver">v{{ preview.manifest.version }}</span>
              <span v-if="preview.previousVersion" class="ext-tag is-warn">
                自 v{{ preview.previousVersion }} 升级
              </span>
            </div>
            <div class="ext-pkg-sub">
              <code class="ext-code">{{ preview.manifest.id }}</code>
              <span v-if="preview.manifest.publisher">
                · {{ preview.manifest.publisher }}
              </span>
            </div>
            <div class="ext-pkg-sub">
              SHA-256：<code class="ext-code"
                >{{ preview.sha256.slice(0, 24) }}…</code
              >
            </div>
          </div>

          <div v-if="preview.requiresReconfirm" class="ext-slot-alert">
            本次更新包含新增或曾撤销的权限，必须由你明确勾选确认后才能生效。
          </div>
          <div
            v-if="previewCapabilityBlockers(preview).length"
            class="ext-slot-alert"
          >
            当前宿主无法运行以下必需能力，插件不能安装或启用：
            {{ previewCapabilityBlockers(preview).join('、') }}
          </div>
          <div
            v-if="preview.unsupportedOptionalPermissions?.length"
            class="ext-slot-alert"
          >
            以下可选权限当前不可用，保留清单信息但不会授予：
            {{ preview.unsupportedOptionalPermissions.join('、') }}
          </div>

          <div class="ext-perm-list">
            <div class="ext-perm-heading">必需权限</div>
            <label
              v-for="perm in preview.manifest.permissions"
              :key="perm"
              class="ext-perm-item"
            >
              <input
                v-model="previewGrants"
                type="checkbox"
                :value="perm"
                :disabled="!permissionSupported(preview.manifest, perm)"
              />
              <div>
                <div class="ext-perm-name">
                  <span>{{ permissionLabel(perm) }}</span>
                  <code class="ext-code">{{ perm }}</code>
                  <span
                    v-if="preview.addedPermissions.includes(perm)"
                    class="ext-tag is-warn"
                  >
                    新增
                  </span>
                  <span
                    v-if="preview.previouslyRevoked.includes(perm)"
                    class="ext-tag is-danger"
                  >
                    曾撤销
                  </span>
                </div>
                <div class="ext-perm-desc">{{ permissionDesc(perm) }}</div>
                <div
                  v-if="!permissionSupported(preview.manifest, perm)"
                  class="ext-perm-desc"
                >
                  当前插件或运行环境不支持此权限。
                </div>
              </div>
            </label>

            <template v-if="preview.manifest.optionalPermissions?.length">
              <div class="ext-perm-heading">可选权限</div>
              <label
                v-for="perm in preview.manifest.optionalPermissions"
                :key="perm"
                class="ext-perm-item"
              >
                <input
                  v-model="previewGrants"
                  type="checkbox"
                  :value="perm"
                  :disabled="!permissionSupported(preview.manifest, perm)"
                />
                <div>
                  <div class="ext-perm-name">
                    <span>{{ permissionLabel(perm) }}</span>
                    <code class="ext-code">{{ perm }}</code>
                  </div>
                  <div class="ext-perm-desc">{{ permissionDesc(perm) }}</div>
                  <div
                    v-if="!permissionSupported(preview.manifest, perm)"
                    class="ext-perm-desc"
                  >
                    当前插件或运行环境不支持此权限。
                  </div>
                </div>
              </label>
            </template>
          </div>

          <div class="ext-modal-actions">
            <button type="button" class="ext-btn" @click="preview = null">
              取消
            </button>
            <button
              type="button"
              class="ext-btn"
              :class="{ 'ext-btn-primary': !hasTheme(preview.manifest) }"
              :disabled="busy || previewCapabilityBlockers(preview).length > 0"
              @click="confirmInstall(false)"
            >
              {{ preview.isUpdate ? '确认更新' : '导入（默认停用）' }}
            </button>
            <button
              v-if="hasTheme(preview.manifest)"
              type="button"
              class="ext-btn ext-btn-primary"
              :disabled="
                busy ||
                extState.safeMode ||
                previewCapabilityBlockers(preview).length > 0 ||
                !preview.manifest.permissions.every(p =>
                  previewGrants.includes(p)
                )
              "
              @click="confirmInstall(true)"
            >
              {{ preview.isUpdate ? '更新并应用' : '安装并应用' }}
            </button>
          </div>
        </div>
      </div>

      <!-- 权限管理弹窗 -->
      <div
        v-if="editingPkg"
        class="ext-modal-backdrop"
        role="dialog"
        aria-modal="true"
        aria-label="管理插件权限"
        @click.self="editingPkg = null"
      >
        <div class="ext-modal">
          <h4>权限管理 · {{ editingPkg.name }}</h4>
          <p class="ext-banner-desc">
            撤销必需权限将立即停用该插件并保留撤销记录，直至你再次显式授权。
          </p>
          <div class="ext-perm-list">
            <label
              v-for="perm in allPermissions(editingPkg)"
              :key="perm"
              class="ext-perm-item"
            >
              <input
                v-model="editingGrants"
                type="checkbox"
                :value="perm"
                :disabled="!permissionSupported(editingPkg, perm)"
              />
              <div>
                <div class="ext-perm-name">
                  <span>{{ permissionLabel(perm) }}</span>
                  <code class="ext-code">{{ perm }}</code>
                  <span
                    v-if="editingPkg.permissions.includes(perm)"
                    class="ext-tag"
                  >
                    必需
                  </span>
                </div>
                <div class="ext-perm-desc">{{ permissionDesc(perm) }}</div>
                <div
                  v-if="!permissionSupported(editingPkg, perm)"
                  class="ext-perm-desc"
                >
                  当前插件或运行环境不支持此权限。
                </div>
              </div>
            </label>
          </div>
          <div class="ext-modal-actions">
            <button type="button" class="ext-btn" @click="editingPkg = null">
              取消
            </button>
            <button
              type="button"
              class="ext-btn ext-btn-primary"
              @click="savePermissions"
            >
              保存权限
            </button>
          </div>
        </div>
      </div>

      <!-- 卸载确认弹窗 -->
      <div
        v-if="uninstallTarget"
        class="ext-modal-backdrop"
        role="dialog"
        aria-modal="true"
        aria-label="卸载插件"
        @click.self="uninstallTarget = null"
      >
        <div class="ext-modal">
          <h4>卸载 {{ uninstallTarget.name }}</h4>
          <p class="ext-banner-desc">
            卸载前会自动停用该插件并清理其槽位绑定，当前播放进度不受影响。
          </p>
          <label class="ext-perm-item">
            <input v-model="uninstallRemoveConfig" type="checkbox" />
            <span>同时删除该插件保存在当前账号下的私有配置</span>
          </label>
          <div class="ext-modal-actions">
            <button
              type="button"
              class="ext-btn"
              @click="uninstallTarget = null"
            >
              取消
            </button>
            <button
              type="button"
              class="ext-btn ext-btn-danger"
              @click="confirmUninstall"
            >
              确认卸载
            </button>
          </div>
        </div>
      </div>
    </Teleport>
  </section>
</template>

<script>
import { BUILTIN_SLOTS } from '@/extensions/builtins';
import {
  capabilitySupportsManifest,
  PERMISSION_META,
  PLUGIN_CAPABILITIES,
} from '@/extensions/contract';
import { extensionManager } from '@/extensions/manager';

export default {
  name: 'ExtensionManagerPanel',
  data() {
    return {
      feedback: null,
      busy: false,
      preview: null,
      previewGrants: [],
      editingPkg: null,
      editingGrants: [],
      uninstallTarget: null,
      uninstallRemoveConfig: false,
    };
  },
  computed: {
    displayQuality() {
      const quality = this.extState.glassQuality;
      return this.platform === 'mobile' && quality === 'high'
        ? 'standard'
        : quality;
    },
    hasGlass() {
      return Boolean(extensionManager.activeEngine?.material);
    },
    slots() {
      return BUILTIN_SLOTS.filter(
        slot =>
          (!slot.id.startsWith('client.') &&
            !Object.hasOwn(PLUGIN_CAPABILITIES.embeddedSlots, slot.id)) ||
          this.candidatesFor(slot.id).length > 0
      );
    },
    extState() {
      return extensionManager.state;
    },
    platform() {
      return extensionManager.currentPlatform;
    },
    platformLabel() {
      return this.platform === 'mobile' ? '移动端' : '桌面端';
    },
  },
  methods: {
    setGlassQuality(quality) {
      extensionManager.setGlassQuality(quality);
    },
    notify(kind, text) {
      this.feedback = { kind, text };
    },
    permissionLabel(key) {
      return PERMISSION_META[key]?.label || key;
    },
    permissionDesc(key) {
      return PERMISSION_META[key]?.desc || '';
    },
    permissionSupported(manifest, key) {
      return capabilitySupportsManifest(
        'permissions',
        key,
        manifest,
        this.extState.runtimeCapabilities.available
      );
    },
    previewCapabilityBlockers(preview) {
      const issues = preview?.capabilityIssues || {};
      return [
        ...(issues.requiredPermissions || []),
        ...(issues.unsupportedSlots || []),
        ...(issues.unavailableSlots || []),
      ];
    },
    selectedFor(slotId) {
      return extensionManager.getSelectedPluginId(this.platform, slotId);
    },
    candidatesFor(slotId) {
      return extensionManager.getSlotCandidates(this.platform, slotId);
    },
    slotError(slotId) {
      return this.extState.slotErrors[`${this.platform}:${slotId}`] || null;
    },
    uniqueSlots(pkg) {
      return Array.from(new Set((pkg.contributes || []).map(c => c.slot)));
    },
    allPermissions(pkg) {
      return Array.from(
        new Set([
          ...(pkg.permissions || []),
          ...(pkg.optionalPermissions || []),
        ])
      );
    },
    async onToggleSafeMode(enabled) {
      try {
        await extensionManager.setSafeMode(enabled);
        this.notify(
          'info',
          enabled ? '已开启安全模式，所有槽位暂时回退默认' : '已退出安全模式'
        );
      } catch (err) {
        this.notify('error', String(err?.message || err));
      }
    },
    async onToggleScripts(enabled) {
      try {
        await extensionManager.setScriptsEnabled(enabled);
        this.notify(
          'info',
          enabled
            ? '已开启受控脚本与选曲策略运行时'
            : '已关闭脚本与选曲策略，仅保留声明式界面能力'
        );
      } catch (err) {
        this.notify('error', String(err?.message || err));
      }
    },
    async onRestoreDefaults() {
      try {
        await extensionManager.restoreDefaults(this.platform);
        this.notify(
          'success',
          `已将${this.platformLabel}全部槽位恢复为内置默认`
        );
      } catch (err) {
        this.notify('error', String(err?.message || err));
      }
    },
    async onSelectSlot(slotId, value) {
      try {
        await extensionManager.selectSlot(this.platform, slotId, value);
        this.notify('success', '已更新槽位选择');
      } catch (err) {
        this.notify('error', String(err?.message || err));
      }
    },
    async onTogglePlugin(pkg, enabled) {
      try {
        await extensionManager.setEnabled(pkg.id, enabled);
        this.notify(
          'success',
          enabled ? `已启用 ${pkg.name}` : `已停用 ${pkg.name}`
        );
      } catch (err) {
        this.notify('error', String(err?.message || err));
        if (!pkg.builtin && enabled) this.openPermModal(pkg);
      }
    },
    async onImportClick() {
      if (process.env.IS_TAURI && window.__TAURI__?.core) {
        try {
          const preview = await extensionManager.pickAndPreviewNative();
          if (!preview) return;
          this.openPreview(preview);
        } catch (err) {
          this.notify('error', String(err?.message || err));
        }
        return;
      }
      this.$refs.fileInput?.click();
    },
    async onWebFileSelected(e) {
      const file = e.target.files?.[0];
      e.target.value = '';
      if (!file) return;
      try {
        const bytes = new Uint8Array(await file.arrayBuffer());
        const preview = await extensionManager.previewArchiveBytes(
          file.name,
          bytes
        );
        this.openPreview(preview);
      } catch (err) {
        this.notify('error', String(err?.message || err));
      }
    },
    openPreview(preview) {
      this.preview = preview;
      const revoked = new Set(preview.previouslyRevoked || []);
      this.previewGrants = (preview.manifest.permissions || []).filter(
        p => !revoked.has(p) && this.permissionSupported(preview.manifest, p)
      );
    },
    hasTheme(pkg) {
      return extensionManager.supportsTheme(pkg, this.platform);
    },
    async applyTheme(pkg) {
      if (this.busy) return;
      this.busy = true;
      try {
        await extensionManager.applyTheme(this.platform, pkg.id);
        this.notify('success', '已应用 ' + pkg.name);
      } catch (err) {
        this.notify('error', String(err?.message || err));
      } finally {
        this.busy = false;
      }
    },
    async confirmInstall(apply = false) {
      if (!this.preview || this.busy) return;
      this.busy = true;
      const current = this.preview;
      const platform = this.platform;
      const profile = this.extState.profile;
      let installed = false;
      try {
        await extensionManager.installPackage({
          path: current.path,
          pluginId: current.manifest.id,
          expectedSha256: current.sha256,
          bytes: current.bytes,
          grantedPermissions: [...this.previewGrants],
        });
        this.preview = null;
        if (profile !== this.extState.profile) return;
        installed = true;
        if (apply) {
          await extensionManager.applyTheme(platform, current.manifest.id);
          this.notify('success', '已安装并应用 ' + current.manifest.name);
          return;
        }
        this.notify(
          'success',
          current.isUpdate
            ? `已更新 ${current.manifest.name} 到 v${current.manifest.version}`
            : `已导入 ${current.manifest.name}（默认处于停用状态）`
        );
      } catch (err) {
        const reason = String(err?.message || err);
        this.notify(
          'error',
          installed ? '已安装，应用失败。' + reason : reason
        );
      } finally {
        this.busy = false;
      }
    },
    openPermModal(pkg) {
      this.editingPkg = pkg;
      this.editingGrants = pkg.grantedPermissions.filter(p =>
        this.permissionSupported(pkg, p)
      );
    },
    async savePermissions() {
      if (!this.editingPkg) return;
      const all = this.allPermissions(this.editingPkg).filter(p =>
        this.permissionSupported(this.editingPkg, p)
      );
      const granted = this.editingGrants;
      const revoked = all.filter(p => !granted.includes(p));
      try {
        await extensionManager.updatePermissions(
          this.editingPkg.id,
          granted,
          revoked
        );
        this.editingPkg = null;
        this.notify('success', '权限配置已更新');
      } catch (err) {
        this.notify('error', String(err?.message || err));
      }
    },
    openUninstallModal(pkg) {
      this.uninstallTarget = pkg;
      this.uninstallRemoveConfig = false;
    },
    async confirmUninstall() {
      if (!this.uninstallTarget) return;
      const target = this.uninstallTarget;
      try {
        await extensionManager.uninstallPackage(
          target.id,
          this.uninstallRemoveConfig
        );
        this.uninstallTarget = null;
        this.notify('success', `已卸载 ${target.name}`);
      } catch (err) {
        this.notify('error', String(err?.message || err));
      }
    },
  },
};
</script>

<style lang="scss" scoped>
.ext-panel {
  display: flex;
  flex-direction: column;
  gap: 18px;
  padding-bottom: 36px;
}
.ext-panel-title {
  font-size: 20px;
  font-weight: 700;
  color: var(--color-text);
  line-height: 1.3;
}
.glass-quality {
  color: var(--color-text);
  margin-block: 16px;
  select {
    font: inherit;
    color: inherit;
    background: var(--color-solid-bg);
    border: 1px solid var(--color-popup-border);
    border-radius: 12px;
    padding: 6px 12px;
  }
}
.ext-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
}
.ext-subtitle {
  margin: 4px 0 0;
  font-size: 13px;
  color: var(--color-secondary);
  line-height: 1.5;
}
.ext-header-actions {
  display: flex;
  gap: 10px;
  flex-wrap: wrap;
}
.ext-hidden-input {
  display: none;
}

.ext-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding: 14px 16px;
  border-radius: 14px;
  background: var(--color-secondary-bg);
  border: 1px solid var(--color-popup-border);
  &.is-warning {
    background: rgba(217, 119, 6, 0.12);
    border-color: rgba(217, 119, 6, 0.35);
  }
}
.ext-banner-title {
  font-size: 14px;
  font-weight: 700;
  color: var(--color-text);
}
.ext-banner-desc {
  margin-top: 4px;
  font-size: 12.5px;
  color: var(--color-secondary);
  line-height: 1.5;
}

.ext-feedback {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 14px;
  border-radius: 10px;
  font-size: 13px;
  background: var(--color-primary-bg);
  color: var(--color-primary);
  &.is-error {
    background: rgba(220, 38, 38, 0.12);
    color: #dc2626;
  }
}
.ext-link-btn {
  border: none;
  background: transparent;
  color: inherit;
  font-weight: 600;
  cursor: pointer;
}

.ext-block {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.ext-block-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  h4 {
    margin: 0;
    font-size: 15px;
    font-weight: 700;
    color: var(--color-text);
  }
}

.ext-slot-list,
.ext-pkg-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.ext-slot-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding: 12px 14px;
  border-radius: 12px;
  background: var(--color-secondary-bg);
  border: 1px solid var(--color-popup-border);
}
.ext-slot-meta {
  flex: 1 1 auto;
  min-width: 0;
}
.ext-slot-ctrl {
  flex-shrink: 0;
}
.ext-slot-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
  font-weight: 600;
  color: var(--color-text);
}
.ext-slot-desc {
  margin-top: 3px;
  font-size: 12px;
  color: var(--color-secondary);
}
.ext-slot-alert {
  margin-top: 6px;
  padding: 6px 10px;
  border-radius: 8px;
  background: rgba(220, 38, 38, 0.1);
  color: #dc2626;
  font-size: 12px;
}
.ext-banner-switches {
  display: flex;
  align-items: center;
  gap: 14px;
  flex-shrink: 0;
  flex-wrap: wrap;
}
.ext-select {
  width: 240px;
  padding: 7px 12px;
  border-radius: 9px;
  border: 1px solid var(--color-popup-border);
  background: var(--color-body-bg);
  color: var(--color-text);
  font-size: 13px;
}

.ext-pkg-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 16px;
  border-radius: 14px;
  background: var(--color-secondary-bg);
  border: 1px solid var(--color-popup-border);
  &.is-enabled {
    border-color: var(--color-primary);
  }
  &.is-quarantined {
    border-color: rgba(220, 38, 38, 0.45);
  }
}
.ext-pkg-top {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 14px;
}
.ext-pkg-name {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 14.5px;
  font-weight: 700;
  color: var(--color-text);
}
.ext-ver {
  font-size: 12px;
  font-weight: 600;
  color: var(--color-secondary);
}
.ext-pkg-sub {
  margin-top: 3px;
  font-size: 12px;
  color: var(--color-secondary);
  display: flex;
  gap: 6px;
  flex-wrap: wrap;
  align-items: center;
}
.ext-pkg-desc {
  margin: 0;
  font-size: 13px;
  color: var(--color-secondary);
  line-height: 1.5;
}
.ext-pkg-footer {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  justify-content: flex-end;
}

.ext-code {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 11.5px;
  padding: 1px 6px;
  border-radius: 5px;
  background: rgba(128, 128, 128, 0.12);
}
.ext-chip-row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.ext-chip {
  font-size: 11.5px;
  padding: 3px 8px;
  border-radius: 999px;
  background: rgba(128, 128, 128, 0.12);
  color: var(--color-secondary);
  &.is-granted {
    background: var(--color-primary-bg);
    color: var(--color-primary);
  }
  &.is-revoked {
    background: rgba(220, 38, 38, 0.12);
    color: #dc2626;
    text-decoration: line-through;
  }
}
.ext-tag {
  font-size: 11px;
  font-weight: 600;
  padding: 2px 7px;
  border-radius: 999px;
  background: var(--color-primary-bg);
  color: var(--color-primary);
  &.is-warn {
    background: rgba(217, 119, 6, 0.16);
    color: #b45309;
  }
  &.is-danger {
    background: rgba(220, 38, 38, 0.14);
    color: #dc2626;
  }
}

.ext-btn {
  padding: 7px 14px;
  border-radius: 9px;
  border: 1px solid var(--color-popup-border);
  background: var(--color-secondary-bg);
  color: var(--color-text);
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  &:hover {
    border-color: var(--color-primary);
  }
  &.ext-btn-primary {
    background: var(--color-primary);
    border-color: var(--color-primary);
    color: var(--theme-on-accent, #ffffff);
  }
  &.ext-btn-danger {
    color: #dc2626;
    border-color: rgba(220, 38, 38, 0.32);
  }
  &.ext-btn-sm {
    padding: 5px 11px;
    font-size: 12px;
  }
}

.ext-switch {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  cursor: pointer;
  flex-shrink: 0;
  input {
    display: none;
  }
  .ext-switch-track {
    width: 36px;
    height: 20px;
    border-radius: 999px;
    background: rgba(128, 128, 128, 0.35);
    position: relative;
    transition: background 0.18s;
    &::after {
      content: '';
      position: absolute;
      top: 2px;
      left: 2px;
      width: 16px;
      height: 16px;
      border-radius: 50%;
      background: #ffffff;
      transition: transform 0.18s;
    }
  }
  input:checked + .ext-switch-track {
    background: var(--color-primary);
    &::after {
      transform: translateX(16px);
    }
  }
  .ext-switch-label {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--color-text);
  }
}

// 即使导入的前景与背景同色，也要保留可见的恢复入口。
.ext-btn.ext-restore {
  color: ButtonText;
  background: ButtonFace;
  border: 1px solid ButtonBorder;
  color-scheme: light dark;
}

html[data-mobile='true'] .ext-panel {
  .ext-panel-title {
    font-size: 18px;
  }
  .ext-banner,
  .ext-slot-row {
    flex-direction: column;
    align-items: stretch;
  }
  .ext-select {
    width: 100%;
  }
}
</style>

<style lang="scss">
.ext-modal-backdrop {
  // 权限核对窗口沿用宿主独立配色。
  --color-text: #17201e;
  --color-secondary: #525e5c;
  --color-primary: #2457cb;
  --color-primary-bg: #e4ebfc;
  --color-secondary-bg: #f2f4f7;
  --color-popup-bg: #fff;
  --color-popup-border: #d4d8de;
  --theme-on-accent: #fff;
  position: fixed;
  inset: 0;
  z-index: 1050;
  background: rgba(0, 0, 0, 0.52);
  backdrop-filter: blur(10px);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 20px;

  .ext-modal {
    width: 100%;
    max-width: 520px;
    max-height: 82vh;
    overflow-y: auto;
    padding: 20px 22px;
    border-radius: 16px;
    background: var(--color-popup-bg, var(--color-solid-bg));
    border: 1px solid var(--color-popup-border);
    box-shadow: var(--color-popup-shadow);
    color: var(--color-text);
    display: flex;
    flex-direction: column;
    gap: 14px;
    h4 {
      margin: 0;
      font-size: 16px;
      font-weight: 700;
      color: var(--color-text);
    }
  }
  .ext-modal-meta {
    display: flex;
    flex-direction: column;
    gap: 4px;
    color: var(--color-text);
  }
  .ext-modal-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    color: var(--color-text);
  }
  .ext-ver {
    font-size: 12px;
    font-weight: 600;
    color: var(--color-secondary);
  }
  .ext-pkg-sub,
  .ext-banner-desc,
  .ext-perm-desc {
    font-size: 12px;
    color: var(--color-secondary);
    line-height: 1.5;
  }
  .ext-code {
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 11.5px;
    padding: 1px 6px;
    border-radius: 5px;
    background: rgba(128, 128, 128, 0.16);
    color: var(--color-text);
  }
  .ext-tag {
    font-size: 11px;
    font-weight: 600;
    padding: 2px 7px;
    border-radius: 999px;
    background: var(--color-primary-bg);
    color: var(--color-primary);
    &.is-warn {
      background: rgba(217, 119, 6, 0.16);
      color: #b45309;
    }
    &.is-danger {
      background: rgba(220, 38, 38, 0.16);
      color: #dc2626;
    }
  }
  .ext-slot-alert {
    padding: 8px 10px;
    border-radius: 8px;
    background: rgba(220, 38, 38, 0.12);
    color: #ef4444;
    font-size: 12px;
  }
  .ext-perm-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .ext-perm-heading {
    font-size: 12px;
    font-weight: 700;
    color: var(--color-secondary);
    margin-top: 2px;
  }
  .ext-perm-item {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 9px 10px;
    border-radius: 10px;
    background: var(--color-secondary-bg);
    color: var(--color-text);
    cursor: pointer;
    input {
      margin-top: 3px;
    }
  }
  .ext-perm-name {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 13px;
    font-weight: 600;
    color: var(--color-text);
  }
  .ext-modal-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 10px;
    padding-top: 4px;
  }
  .ext-btn {
    padding: 7px 14px;
    border-radius: 9px;
    border: 1px solid var(--color-popup-border);
    background: var(--color-secondary-bg);
    color: var(--color-text);
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    &.ext-btn-primary {
      background: var(--color-primary);
      border-color: var(--color-primary);
      color: var(--theme-on-accent, #ffffff);
    }
    &.ext-btn-danger {
      color: #ef4444;
      border-color: rgba(239, 68, 68, 0.35);
    }
  }
}

html[data-mobile='true']
  [data-theme='dark']
  .ext-modal-backdrop
  .ext-btn-primary {
  color: var(--color-solid-bg);
}

[data-theme='dark'] .ext-modal-backdrop {
  --color-text: #f5f7fa;
  --color-secondary: #ced2d7;
  --color-primary: #315dd4;
  --color-primary-bg: #dce5ff;
  --color-secondary-bg: #30343e;
  --color-popup-bg: #1c2029;
  --color-popup-border: #424955;
  --color-solid-bg: #fff;
  .ext-tag.is-warn {
    background: rgba(245, 158, 11, 0.22);
    color: #fbbf24;
  }
  .ext-tag.is-danger {
    background: rgba(239, 68, 68, 0.22);
    color: #f87171;
  }
  .ext-pkg-sub,
  .ext-banner-desc,
  .ext-perm-desc,
  .ext-perm-heading,
  .ext-ver {
    color: rgba(238, 241, 246, 0.68);
  }
}
</style>
