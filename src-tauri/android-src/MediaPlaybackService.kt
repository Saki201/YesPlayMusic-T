package __YPM_PACKAGE__

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.support.v4.media.MediaMetadataCompat
import android.support.v4.media.session.MediaSessionCompat
import android.support.v4.media.session.PlaybackStateCompat
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.media.app.NotificationCompat.MediaStyle
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicLong

/**
 * Android 原生媒体保活与系统媒体中心服务：
 * - ForegroundService (mediaPlayback) 防止切后台/锁屏被系统冻结 WebView 音频；
 * - MediaSessionCompat 对接通知栏控制卡片、锁屏封面进度、蓝牙耳机/车载线控；
 * - ACTION_AUDIO_BECOMING_NOISY 处理拔耳机/蓝牙断开自动暂停。
 *
 * 注意：音频播放发生在 Chromium WebView 的 `<audio>` 中，Chromium 已内置完整的
 * Android AudioFocus 管理。本服务绝不再发起第二个 AUDIOFOCUS_GAIN 请求，
 * 避免在 ColorOS 16 / Android 16 等严格单焦点 ROM 上同进程互相踢掉焦点引发秒暂停死循环。
 */
class MediaPlaybackService : Service() {

  companion object {
    private const val CHANNEL_ID = "ypm_playback_channel"
    private const val NOTIFICATION_ID = 27232
    private const val COVER_SIZE = 256
    private const val MAX_COVER_BYTES = 8 * 1024 * 1024
    private const val SEEK_DRIFT_MS = 1500L
    private const val PLAYBACK_RESYNC_MS = 15_000L

    private const val ACTION_UPDATE = "__YPM_PACKAGE__.ACTION_UPDATE"
    private const val ACTION_PLAY_PAUSE = "__YPM_PACKAGE__.ACTION_PLAY_PAUSE"
    private const val ACTION_NEXT = "__YPM_PACKAGE__.ACTION_NEXT"
    private const val ACTION_PREV = "__YPM_PACKAGE__.ACTION_PREV"
    private const val ACTION_STOP = "__YPM_PACKAGE__.ACTION_STOP"

    private const val EXTRA_TITLE = "title"
    private const val EXTRA_ARTIST = "artist"
    private const val EXTRA_ALBUM = "album"
    private const val EXTRA_COVER_URL = "coverUrl"
    private const val EXTRA_PLAYING = "playing"
    private const val EXTRA_POSITION_MS = "positionMs"
    private const val EXTRA_DURATION_MS = "durationMs"
    private const val EXTRA_FORCE_SYNC = "force_sync"

    fun update(
      context: Context,
      title: String,
      artist: String,
      album: String,
      coverUrl: String,
      playing: Boolean,
      positionMs: Long,
      durationMs: Long,
      forceSync: Boolean = false
    ) {
      val intent = Intent(context, MediaPlaybackService::class.java).apply {
        action = ACTION_UPDATE
        putExtra(EXTRA_TITLE, title)
        putExtra(EXTRA_ARTIST, artist)
        putExtra(EXTRA_ALBUM, album)
        putExtra(EXTRA_COVER_URL, coverUrl)
        putExtra(EXTRA_PLAYING, playing)
        putExtra(EXTRA_POSITION_MS, positionMs)
        putExtra(EXTRA_DURATION_MS, durationMs)
        putExtra(EXTRA_FORCE_SYNC, forceSync)
      }
      try {
        if (playing && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
          ContextCompat.startForegroundService(context, intent)
        } else {
          context.startService(intent)
        }
      } catch (_: Throwable) {
        // Android 12+ 后台限制场景下安全降级，避免崩溃
      }
    }

    fun stop(context: Context) {
      try {
        context.stopService(Intent(context, MediaPlaybackService::class.java))
      } catch (_: Throwable) {
      }
    }
  }

  private lateinit var mediaSession: MediaSessionCompat
  private var wakeLock: PowerManager.WakeLock? = null
  private val coverExecutor = Executors.newSingleThreadExecutor()
  private val mainHandler = Handler(Looper.getMainLooper())

  private var curTitle: String = "YesPlayMusic-T"
  private var curArtist: String = ""
  private var curAlbum: String = ""
  private var curCoverUrl: String = ""
  // 系统媒体卡片可能仍持有已发布的位图，替换时交由系统回收。
  private var publishedCoverBitmap: Bitmap? = null
  private val coverGeneration = AtomicLong()
  private var curPlaying: Boolean = false
  private var curPositionMs: Long = 0L
  private var curDurationMs: Long = 0L
  private var noisyRegistered: Boolean = false
  private var foregroundActive: Boolean = false
  private var lastPlaybackTimeMs: Long? = null
  private var lastPlaybackPositionMs = 0L
  private var lastPlaybackPlaying = false

  private val becomingNoisyReceiver = object : BroadcastReceiver() {
    override fun onReceive(context: Context?, intent: Intent?) {
      if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY && curPlaying) {
        MainActivity.dispatchCommand("pause")
      }
    }
  }

  override fun onCreate() {
    super.onCreate()
    createNotificationChannel()

    mediaSession = MediaSessionCompat(this, "YesPlayMusic-T").apply {
      setCallback(object : MediaSessionCompat.Callback() {
        override fun onPlay() {
          MainActivity.dispatchCommand("play")
        }

        override fun onPause() {
          MainActivity.dispatchCommand("pause")
        }

        override fun onSkipToNext() {
          MainActivity.dispatchCommand("next")
        }

        override fun onSkipToPrevious() {
          MainActivity.dispatchCommand("prev")
        }

        override fun onSeekTo(pos: Long) {
          val sec = (pos.coerceAtLeast(0L) / 1000.0).toString()
          MainActivity.dispatchCommand("seek", sec)
        }

        override fun onStop() {
          MainActivity.dispatchCommand("pause")
        }
      })
      isActive = true
    }

    val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
    wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "YesPlayMusicT::PlaybackWakeLock").apply {
      setReferenceCounted(false)
    }

    try {
      val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        registerReceiver(becomingNoisyReceiver, filter, Context.RECEIVER_NOT_EXPORTED)
      } else {
        @Suppress("DEPRECATION")
        registerReceiver(becomingNoisyReceiver, filter)
      }
      noisyRegistered = true
    } catch (_: Throwable) {
    }
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    when (intent?.action) {
      ACTION_PLAY_PAUSE -> {
        MainActivity.dispatchCommand(if (curPlaying) "pause" else "play")
      }
      ACTION_NEXT -> {
        MainActivity.dispatchCommand("next")
      }
      ACTION_PREV -> {
        MainActivity.dispatchCommand("prev")
      }
      ACTION_STOP -> {
        MainActivity.dispatchCommand("pause")
        stopForegroundCompat(true)
        stopSelf()
        return START_NOT_STICKY
      }
      ACTION_UPDATE -> {
        val nextTitle = intent.getStringExtra(EXTRA_TITLE)?.takeIf { it.isNotBlank() } ?: curTitle
        val nextArtist = intent.getStringExtra(EXTRA_ARTIST) ?: ""
        val nextAlbum = intent.getStringExtra(EXTRA_ALBUM) ?: ""
        val nextCover = intent.getStringExtra(EXTRA_COVER_URL) ?: ""
        val nextPlaying = intent.getBooleanExtra(EXTRA_PLAYING, false)
        val nextPos = intent.getLongExtra(EXTRA_POSITION_MS, 0L).coerceAtLeast(0L)
        val nextDur = intent.getLongExtra(EXTRA_DURATION_MS, 0L).coerceAtLeast(0L)
        val forceSync = intent.getBooleanExtra(EXTRA_FORCE_SYNC, false)

        val initial = lastPlaybackTimeMs == null
        val coverChanged = nextCover != curCoverUrl
        val playingChanged = nextPlaying != curPlaying
        val metadataChanged = initial || coverChanged || nextTitle != curTitle ||
          nextArtist != curArtist || nextAlbum != curAlbum || nextDur != curDurationMs
        curTitle = nextTitle
        curArtist = nextArtist
        curAlbum = nextAlbum
        curCoverUrl = nextCover
        curPlaying = nextPlaying
        curPositionMs = nextPos
        curDurationMs = nextDur

        if (curPlaying) {
          acquireWakeLock()
        } else {
          releaseWakeLock()
        }

        if (coverChanged) {
          val generation = coverGeneration.incrementAndGet()
          replaceCover(null)
          if (nextCover.isNotBlank()) {
            loadCoverAsync(nextCover, generation)
          }
        }

        if (metadataChanged) {
          syncMetadata()
        }
        val now = SystemClock.elapsedRealtime()
        val elapsed = lastPlaybackTimeMs?.let { (now - it).coerceAtLeast(0L) } ?: 0L
        val interpolated = lastPlaybackPositionMs + (if (lastPlaybackPlaying) elapsed else 0L)
        val expected = if (curDurationMs > 0) interpolated.coerceAtMost(curDurationMs) else interpolated
        if (forceSync || metadataChanged || playingChanged ||
          kotlin.math.abs(curPositionMs - expected) > SEEK_DRIFT_MS || elapsed >= PLAYBACK_RESYNC_MS
        ) {
          syncPlayback(now)
        }
        if (metadataChanged || playingChanged || !foregroundActive) {
          updateNotification()
        }
      }
    }
    return START_NOT_STICKY
  }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onDestroy() {
    releaseWakeLock()
    if (noisyRegistered) {
      try {
        unregisterReceiver(becomingNoisyReceiver)
      } catch (_: Throwable) {
      }
      noisyRegistered = false
    }
    coverGeneration.incrementAndGet()
    coverExecutor.shutdownNow()
    replaceCover(null)
    mediaSession.isActive = false
    mediaSession.release()
    super.onDestroy()
  }

  private fun createNotificationChannel() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val channel = NotificationChannel(
        CHANNEL_ID,
        "音乐播放控制",
        NotificationManager.IMPORTANCE_LOW
      ).apply {
        description = "锁屏与通知栏播放控制及后台播放保活"
        setShowBadge(false)
        lockscreenVisibility = Notification.VISIBILITY_PUBLIC
      }
      val nm = getSystemService(NotificationManager::class.java)
      nm?.createNotificationChannel(channel)
    }
  }

  private fun acquireWakeLock() {
    try {
      if (wakeLock?.isHeld == false) {
        // 最长单次 2 小时安全兜底，切歌/心跳自动续期
        wakeLock?.acquire(2 * 60 * 60 * 1000L)
      }
    } catch (_: Throwable) {
    }
  }

  private fun releaseWakeLock() {
    try {
      if (wakeLock?.isHeld == true) {
        wakeLock?.release()
      }
    } catch (_: Throwable) {
    }
  }

  private fun syncMetadata() {
    val metaBuilder = MediaMetadataCompat.Builder()
      .putString(MediaMetadataCompat.METADATA_KEY_TITLE, curTitle)
      .putString(MediaMetadataCompat.METADATA_KEY_ARTIST, curArtist)
      .putString(MediaMetadataCompat.METADATA_KEY_ALBUM, curAlbum)
      .putLong(MediaMetadataCompat.METADATA_KEY_DURATION, curDurationMs)
    publishedCoverBitmap?.let { bmp ->
      metaBuilder.putBitmap(MediaMetadataCompat.METADATA_KEY_ALBUM_ART, bmp)
    }
    mediaSession.setMetadata(metaBuilder.build())
  }

  private fun syncPlayback(now: Long) {
    lastPlaybackTimeMs = now
    lastPlaybackPositionMs = curPositionMs
    lastPlaybackPlaying = curPlaying
    val actions = PlaybackStateCompat.ACTION_PLAY or
      PlaybackStateCompat.ACTION_PAUSE or
      PlaybackStateCompat.ACTION_PLAY_PAUSE or
      PlaybackStateCompat.ACTION_SKIP_TO_NEXT or
      PlaybackStateCompat.ACTION_SKIP_TO_PREVIOUS or
      PlaybackStateCompat.ACTION_SEEK_TO
    val state = if (curPlaying) {
      PlaybackStateCompat.STATE_PLAYING
    } else {
      PlaybackStateCompat.STATE_PAUSED
    }
    val speed = if (curPlaying) 1.0f else 0.0f
    mediaSession.setPlaybackState(
      PlaybackStateCompat.Builder()
        .setActions(actions)
        .setState(state, curPositionMs, speed, now)
        .build()
    )
  }

  private fun servicePendingIntent(action: String, reqCode: Int): PendingIntent {
    val intent = Intent(this, MediaPlaybackService::class.java).setAction(action)
    val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    return PendingIntent.getService(this, reqCode, intent, flags)
  }

  private fun buildNotification(): Notification {
    val openIntent = Intent(this, MainActivity::class.java).apply {
      flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
    }
    val contentPi = PendingIntent.getActivity(
      this,
      0,
      openIntent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )

    val playPauseIcon = if (curPlaying) {
      android.R.drawable.ic_media_pause
    } else {
      android.R.drawable.ic_media_play
    }
    val playPauseLabel = if (curPlaying) "暂停" else "播放"

    val builder = NotificationCompat.Builder(this, CHANNEL_ID)
      .setSmallIcon(R.drawable.ic_stat_music)
      .setContentTitle(curTitle)
      .setContentText(curArtist.ifBlank { curAlbum })
      .setSubText(curAlbum.takeIf { it.isNotBlank() && it != curArtist })
      .setContentIntent(contentPi)
      .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
      .setOnlyAlertOnce(true)
      .setOngoing(curPlaying)
      .addAction(
        android.R.drawable.ic_media_previous,
        "上一首",
        servicePendingIntent(ACTION_PREV, 1)
      )
      .addAction(
        playPauseIcon,
        playPauseLabel,
        servicePendingIntent(ACTION_PLAY_PAUSE, 2)
      )
      .addAction(
        android.R.drawable.ic_media_next,
        "下一首",
        servicePendingIntent(ACTION_NEXT, 3)
      )
      .setStyle(
        MediaStyle()
          .setMediaSession(mediaSession.sessionToken)
          .setShowActionsInCompactView(0, 1, 2)
      )

    publishedCoverBitmap?.let { builder.setLargeIcon(it) }
    return builder.build()
  }

  private fun updateNotification() {
    val notif = buildNotification()
    val nm = getSystemService(NotificationManager::class.java)
    if (curPlaying) {
      if (!foregroundActive) {
        try {
          if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
              NOTIFICATION_ID,
              notif,
              ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
            )
          } else {
            startForeground(NOTIFICATION_ID, notif)
          }
          foregroundActive = true
        } catch (_: Throwable) {
          nm?.notify(NOTIFICATION_ID, notif)
        }
      } else {
        nm?.notify(NOTIFICATION_ID, notif)
      }
    } else {
      if (foregroundActive) {
        stopForegroundCompat(false)
        foregroundActive = false
      }
      nm?.notify(NOTIFICATION_ID, notif)
    }
  }

  private fun stopForegroundCompat(removeNotification: Boolean) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
      stopForeground(if (removeNotification) STOP_FOREGROUND_REMOVE else STOP_FOREGROUND_DETACH)
    } else {
      @Suppress("DEPRECATION")
      stopForeground(removeNotification)
    }
  }

  private fun replaceCover(bitmap: Bitmap?) {
    publishedCoverBitmap = bitmap
  }

  private fun readCoverBytes(input: InputStream): ByteArray? {
    val bytes = ByteArrayOutputStream()
    val chunk = ByteArray(16 * 1024)
    while (true) {
      val count = input.read(chunk)
      if (count < 0) break
      if (bytes.size() + count > MAX_COVER_BYTES) return null
      bytes.write(chunk, 0, count)
    }
    return bytes.toByteArray()
  }

  private fun decodeCover(bytes: ByteArray): Bitmap? {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
    val largest = maxOf(options.outWidth, options.outHeight)
    if (largest <= 0) return null
    var sample = 1
    while (largest / sample >= COVER_SIZE * 2) {
      sample *= 2
    }
    options.inSampleSize = sample
    options.inJustDecodeBounds = false
    val raw = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return null
    if (raw.width <= COVER_SIZE && raw.height <= COVER_SIZE) return raw
    return try {
      Bitmap.createScaledBitmap(raw, COVER_SIZE, COVER_SIZE, true)
    } finally {
      raw.recycle()
    }
  }

  private fun loadCoverAsync(targetUrl: String, generation: Long) {
    coverExecutor.execute {
      if (generation != coverGeneration.get()) return@execute
      val bmp = try {
        val conn = (URL(targetUrl).openConnection() as HttpURLConnection).apply {
          connectTimeout = 8000
          readTimeout = 8000
          instanceFollowRedirects = true
        }
        try {
          if (conn.contentLength > MAX_COVER_BYTES) null else {
            conn.inputStream.use { input -> readCoverBytes(input)?.let(::decodeCover) }
          }
        } finally {
          conn.disconnect()
        }
      } catch (_: Exception) {
        null
      }
      if (bmp != null) {
        mainHandler.post {
          if (generation == coverGeneration.get()) {
            replaceCover(bmp)
            syncMetadata()
            updateNotification()
          } else {
            bmp.recycle()
          }
        }
      }
    }
  }
}
