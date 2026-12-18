package __YPM_PACKAGE__

import android.Manifest
import android.content.Context
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

internal interface ProfileMutationStore {
  fun hasPendingMutation(): Boolean
  fun beginMutation(): Boolean
  fun clearMutation(): Boolean
}

internal class ProfileMutationGate(private val store: ProfileMutationStore) {
  fun hasPendingMutation(): Boolean = store.hasPendingMutation()

  fun beginMutation(): Boolean = store.beginMutation()

  fun finishMutation(vaultUpdated: Boolean, rustSessionUpdated: Boolean): Boolean =
    vaultUpdated && rustSessionUpdated && store.clearMutation()
}

/**
 * Android 端受硬件 Keystore 保护的播放档案存储与本地 URI 权限巡检器。
 *
 * 与 Windows 端 DPAPI `playback/profile.rs` 语义对齐：
 * - 磁盘上绝不明文保存账号 Cookie，仅存放经 AndroidKeyStore AES-256-GCM 加密的密文；
 * - 换号或登出由独立 SharedPreferences mutation lock 先持久化变更状态，再由撤权标记保护密文更新；
 * - 保存稳定本地媒体 URI 凭据并在服务重启时复查读权限，权限失效返回 `PERMISSION_REVOKED`。
 */
object AndroidProfileVault {
  private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
  private const val KEY_ALIAS = "ypm_playback_profile_aes_v1"
  private const val TRANSFORMATION = "AES/GCM/NoPadding"
  private const val GCM_TAG_BITS = 128
  private const val GCM_IV_LEN = 12
  private const val PROFILE_FILE = "active.android-ks"
  private const val PROFILE_REVOKED_FILE = "active.android-ks.revoked"
  private const val URI_GRANTS_FILE = "local-uri-grants.json"
  private const val MUTATION_PREFERENCES = "playback_profile_mutation"
  private const val MUTATION_PENDING_KEY = "pending"

  data class ProfileRecord(val scope: String, val cookie: String)

  data class LocalAccessAudit(val readable: Boolean, val code: String)

  private class SharedPreferencesMutationStore(context: Context) : ProfileMutationStore {
    private val preferences: SharedPreferences =
      context.getSharedPreferences(MUTATION_PREFERENCES, Context.MODE_PRIVATE)

    override fun hasPendingMutation(): Boolean = try {
      preferences.getBoolean(MUTATION_PENDING_KEY, false)
    } catch (_: Throwable) {
      true
    }

    override fun beginMutation(): Boolean = try {
      preferences.edit().putBoolean(MUTATION_PENDING_KEY, true).commit()
    } catch (_: Throwable) {
      false
    }

    override fun clearMutation(): Boolean = try {
      preferences.edit().remove(MUTATION_PENDING_KEY).commit()
    } catch (_: Throwable) {
      false
    }
  }

  private fun mutationGate(context: Context) =
    ProfileMutationGate(SharedPreferencesMutationStore(context.applicationContext))

  fun hasPendingProfileMutation(context: Context): Boolean =
    mutationGate(context).hasPendingMutation()

  fun beginProfileMutation(context: Context): Boolean =
    mutationGate(context).beginMutation()

  fun finishProfileMutation(
    context: Context,
    vaultUpdated: Boolean,
    rustSessionUpdated: Boolean
  ): Boolean = mutationGate(context).finishMutation(vaultUpdated, rustSessionUpdated)

  fun appDataRoot(context: Context): File {
    val root = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
      context.dataDir
    } else {
      File(context.applicationInfo.dataDir)
    }
    return root
  }

  private fun playbackDir(context: Context): File {
    val dir = File(appDataRoot(context), "playback")
    if (!dir.exists()) dir.mkdirs()
    return dir
  }

  private fun profileFile(context: Context): File = File(playbackDir(context), PROFILE_FILE)

  private fun deleteProfileCiphertext(context: Context): Boolean {
    val file = profileFile(context)
    return !file.exists() || (file.delete() && !file.exists())
  }

  private fun revokedFile(context: Context): File = File(playbackDir(context), PROFILE_REVOKED_FILE)

  private fun uriGrantsFile(context: Context): File = File(playbackDir(context), URI_GRANTS_FILE)

  private fun hasLoginCookie(cookie: String): Boolean {
    return cookie.split(';').any { pair ->
      val idx = pair.indexOf('=')
      idx > 0 && pair.substring(0, idx).trim() == "MUSIC_U" && pair.substring(idx + 1).trim().isNotEmpty()
    }
  }

  private fun validScope(scope: String): Boolean {
    if (scope == "guest") return true
    val parts = scope.split('-', limit = 2)
    if (parts.size != 2) return false
    val (kind, id) = parts
    return (kind == "account" || kind == "username") &&
      id.isNotEmpty() && id.length <= 20 && id.all { it.isDigit() }
  }

  private fun getOrCreateKey(): SecretKey? {
    return try {
      val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
      val existing = ks.getKey(KEY_ALIAS, null) as? SecretKey
      if (existing != null) return existing
      val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
      val spec = KeyGenParameterSpec.Builder(
        KEY_ALIAS,
        KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
      )
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .build()
      gen.init(spec)
      gen.generateKey()
    } catch (_: Throwable) {
      null
    }
  }

  private fun atomicWrite(target: File, bytes: ByteArray): Boolean {
    return try {
      target.parentFile?.mkdirs()
      val tmp = File(target.parentFile, ".${target.name}.${System.nanoTime()}.tmp")
      tmp.outputStream().use { out ->
        out.write(bytes)
        out.fd.sync()
      }
      if (!tmp.renameTo(target)) {
        target.delete()
        if (!tmp.renameTo(target)) {
          tmp.delete()
          return false
        }
      }
      true
    } catch (_: Throwable) {
      false
    }
  }

  private fun ensureRevokedMarker(context: Context): Boolean {
    val marker = revokedFile(context)
    if (marker.exists()) return marker.isFile
    return atomicWrite(marker, byteArrayOf(1)) && marker.isFile && marker.length() > 0
  }

  private fun clearRevokedMarker(context: Context): Boolean {
    val marker = revokedFile(context)
    if (!marker.exists()) return true
    return marker.isFile && marker.delete() && !marker.exists()
  }

  private fun invalidateKey(): Boolean {
    return try {
      val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
      if (ks.containsAlias(KEY_ALIAS)) ks.deleteEntry(KEY_ALIAS)
      !ks.containsAlias(KEY_ALIAS)
    } catch (_: Throwable) {
      false
    }
  }

  @Synchronized
  fun save(context: Context, scope: String, cookie: String): Boolean {
    return save(
      context,
      scope,
      cookie,
      { ensureRevokedMarker(context) },
      ::invalidateKey,
      { deleteProfileCiphertext(context) }
    )
  }

  @Synchronized
  internal fun save(
    context: Context,
    scope: String,
    cookie: String,
    writeRevokedMarker: () -> Boolean,
    invalidateEncryptionKey: () -> Boolean,
    deleteOldCiphertext: () -> Boolean
  ): Boolean {
    if (!validScope(scope) || !scope.startsWith("account-") || !hasLoginCookie(cookie)) {
      return revoke(context)
    }
    // 先屏蔽旧档案，直到新密文完整落盘后再开放读取。
    if (!writeRevokedMarker()) {
      if (!invalidateEncryptionKey()) deleteOldCiphertext()
      return false
    }
    val key = getOrCreateKey() ?: return false
    val saved = try {
      val cipher = Cipher.getInstance(TRANSFORMATION)
      cipher.init(Cipher.ENCRYPT_MODE, key)
      val iv = cipher.iv
      val plain = JSONObject()
        .put("scope", scope)
        .put("cookie", cookie)
        .toString()
        .toByteArray(Charsets.UTF_8)
      val encrypted = cipher.doFinal(plain)
      plain.fill(0)
      val blob = ByteArray(1 + iv.size + encrypted.size)
      blob[0] = 1
      System.arraycopy(iv, 0, blob, 1, iv.size)
      System.arraycopy(encrypted, 0, blob, 1 + iv.size, encrypted.size)
      atomicWrite(profileFile(context), blob)
    } catch (_: Throwable) {
      false
    }
    if (!saved) return false
    return clearRevokedMarker(context)
  }

  @Synchronized
  fun load(context: Context): ProfileRecord? {
    return load(context, ::getOrCreateKey)
  }

  @Synchronized
  internal fun load(context: Context, keyProvider: () -> SecretKey?): ProfileRecord? {
    if (revokedFile(context).exists()) return null
    val file = profileFile(context)
    if (!file.isFile) return null
    val key = keyProvider() ?: return null
    return try {
      val blob = file.readBytes()
      if (blob.size <= 1 + GCM_IV_LEN || blob[0].toInt() != 1) return null
      val iv = blob.copyOfRange(1, 1 + GCM_IV_LEN)
      val ciphertext = blob.copyOfRange(1 + GCM_IV_LEN, blob.size)
      val cipher = Cipher.getInstance(TRANSFORMATION)
      cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(GCM_TAG_BITS, iv))
      val plain = cipher.doFinal(ciphertext)
      val json = JSONObject(String(plain, Charsets.UTF_8))
      plain.fill(0)
      val scope = json.optString("scope", "")
      val cookie = json.optString("cookie", "")
      if (validScope(scope) && scope.startsWith("account-") && hasLoginCookie(cookie)) {
        ProfileRecord(scope, cookie)
      } else {
        null
      }
    } catch (_: Throwable) {
      null
    }
  }

  @Synchronized
  fun revoke(context: Context): Boolean = revoke(context, ::invalidateKey)

  @Synchronized
  internal fun revoke(context: Context, invalidateKey: () -> Boolean): Boolean {
    return revoke(
      context,
      { ensureRevokedMarker(context) },
      invalidateKey,
      { deleteProfileCiphertext(context) }
    )
  }

  @Synchronized
  internal fun revoke(
    context: Context,
    writeRevokedMarker: () -> Boolean,
    invalidateEncryptionKey: () -> Boolean,
    deleteOldCiphertext: () -> Boolean
  ): Boolean {
    if (!writeRevokedMarker()) {
      if (!invalidateEncryptionKey()) return deleteOldCiphertext()
    }
    return deleteOldCiphertext()
  }

  @Synchronized
  fun rememberLocalUri(context: Context, uriString: String) {
    val trimmed = uriString.trim()
    if (trimmed.isEmpty()) return
    val list = loadRememberedUris(context).toMutableSet()
    if (list.add(trimmed)) {
      val arr = JSONArray()
      list.take(256).forEach { arr.put(it) }
      atomicWrite(uriGrantsFile(context), arr.toString().toByteArray(Charsets.UTF_8))
    }
  }

  @Synchronized
  fun loadRememberedUris(context: Context): List<String> {
    val file = uriGrantsFile(context)
    if (!file.isFile) return emptyList()
    return try {
      val arr = JSONArray(file.readText(Charsets.UTF_8))
      buildList {
        for (i in 0 until arr.length()) {
          val v = arr.optString(i, "").trim()
          if (v.isNotEmpty()) add(v)
        }
      }
    } catch (_: Throwable) {
      emptyList()
    }
  }

  /**
   * 复查本地文件或 Content URI 可读性；权限被系统回收时返回 `PERMISSION_REVOKED`。
   */
  fun auditLocalAccess(context: Context, uriString: String): LocalAccessAudit {
    val trimmed = uriString.trim()
    if (trimmed.isEmpty()) return LocalAccessAudit(false, "SOURCE_UNAVAILABLE")

    if (trimmed.startsWith("content://")) {
      val parsed = try {
        Uri.parse(trimmed)
      } catch (_: Throwable) {
        return LocalAccessAudit(false, "SOURCE_UNAVAILABLE")
      }
      val hasPersisted = context.contentResolver.persistedUriPermissions.any {
        it.uri == parsed && it.isReadPermission
      }
      return try {
        context.contentResolver.openAssetFileDescriptor(parsed, "r")?.use {
          LocalAccessAudit(true, "OK")
        } ?: LocalAccessAudit(false, if (hasPersisted) "SOURCE_UNAVAILABLE" else "PERMISSION_REVOKED")
      } catch (_: SecurityException) {
        LocalAccessAudit(false, "PERMISSION_REVOKED")
      } catch (_: Throwable) {
        LocalAccessAudit(false, "SOURCE_UNAVAILABLE")
      }
    }

    val audioPerm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      Manifest.permission.READ_MEDIA_AUDIO
    } else {
      Manifest.permission.READ_EXTERNAL_STORAGE
    }
    val filePath = if (trimmed.startsWith("file://")) {
      Uri.parse(trimmed).path ?: ""
    } else {
      trimmed
    }
    if (filePath.isEmpty()) return LocalAccessAudit(false, "SOURCE_UNAVAILABLE")
    val file = File(filePath)
    val inAppPrivate = try {
      val appRoot = appDataRoot(context).canonicalPath
      file.canonicalPath.startsWith(appRoot)
    } catch (_: Throwable) {
      false
    }
    if (!inAppPrivate &&
      ContextCompat.checkSelfPermission(context, audioPerm) != PackageManager.PERMISSION_GRANTED
    ) {
      return LocalAccessAudit(false, "PERMISSION_REVOKED")
    }
    return if (file.isFile && file.canRead()) {
      LocalAccessAudit(true, "OK")
    } else {
      LocalAccessAudit(false, "SOURCE_UNAVAILABLE")
    }
  }
}
