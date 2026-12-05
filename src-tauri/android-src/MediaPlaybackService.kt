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
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.support.v4.media.MediaMetadataCompat
import android.support.v4.media.session.MediaSessionCompat
import android.support.v4.media.session.PlaybackStateCompat
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.media.app.NotificationCompat.MediaStyle
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors

/**
 * Android 原生媒体保活与系统媒体中心服务：
 * - ForegroundService (mediaPlayback) 防止切后台/锁屏被系统冻结 WebView 音频；
 * - MediaSessionCompat 对接通知栏控制卡片、锁屏封面进度、蓝牙耳机/车载线控；
 * - AudioFocus + ACTION_AUDIO_BECOMING_NOISY 处理来电暂停、语音闪避与拔耳机自动暂停。
 */
class MediaPlaybackService : Service() {

  companion object {
    private const val CHANNEL_ID = "ypm_playback_channel"
    private const val NOTIFICATION_ID = 27232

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

    fun update(
      context: Context,
      title: String,
      artist: String,
      album: String,
      coverUrl: String,
      playing: Boolean,
      positionMs: Long,
      durationMs: Long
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
  private lateinit var audioManager: AudioManager
  private var audioFocusRequest: AudioFocusRequest? = null
  private var wakeLock: PowerManager.WakeLock? = null
  private val coverExecutor = Executors.newSingleThreadExecutor()
  private val mainHandler = Handler(Looper.getMainLooper())

  private var curTitle: String = "YesPlayMusic-T"
  private var curArtist: String = ""
  private var curAlbum: String = ""
  private var curCoverUrl: String = ""
  private var curCoverBitmap: Bitmap? = null
  private var curPlaying: Boolean = false
  private var curPositionMs: Long = 0L
  private var curDurationMs: Long = 0L
  private var noisyRegistered: Boolean = false
  private var foregroundActive: Boolean = false
  private var pausedByTransientFocus: Boolean = false

  private val becomingNoisyReceiver = object : BroadcastReceiver() {
    override fun onReceive(context: Context?, intent: Intent?) {
      if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY && curPlaying) {
        MainActivity.dispatchCommand("pause")
      }
    }
  }

  private val audioFocusListener = AudioManager.OnAudioFocusChangeListener { focusChange ->
    when (focusChange) {
      AudioManager.AUDIOFOCUS_LOSS -> {
        pausedByTransientFocus = false
        MainActivity.dispatchCommand("pause")
      }
      AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
        if (curPlaying) {
          pausedByTransientFocus = true
          MainActivity.dispatchCommand("pause")
        }
      }
      AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> {
        MainActivity.dispatchCommand("duck")
      }
      AudioManager.AUDIOFOCUS_GAIN -> {
        MainActivity.dispatchCommand("unduck")
        if (pausedByTransientFocus) {
          pausedByTransientFocus = false
          MainActivity.dispatchCommand("play")
        }
      }
    }
  }

  override fun onCreate() {
    super.onCreate()
    audioManager = getSystemService(Context.AUDIO_SERVICE) as AudioManager
    createNotificationChannel()

    mediaSession = MediaSessionCompat(this, "YesPlayMusic-T").apply {
      setCallback(object : MediaSessionCompat.Callback() {
        override fun onPlay() {
          pausedByTransientFocus = false
          MainActivity.dispatchCommand("play")
        }

        override fun onPause() {
          pausedByTransientFocus = false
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
          pausedByTransientFocus = false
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

        val coverChanged = nextCover != curCoverUrl
        curTitle = nextTitle
        curArtist = nextArtist
        curAlbum = nextAlbum
        curCoverUrl = nextCover
        curPlaying = nextPlaying
        curPositionMs = nextPos
        curDurationMs = nextDur

        if (curPlaying) {
          requestAudioFocus()
          acquireWakeLock()
        } else {
          releaseWakeLock()
        }

        if (coverChanged) {
          curCoverBitmap = null
          if (nextCover.isNotBlank()) {
            loadCoverAsync(nextCover)
          }
        }

        syncMediaSession()
        updateNotification()
      }
    }
    return START_NOT_STICKY
  }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onDestroy() {
    abandonAudioFocus()
    releaseWakeLock()
    if (noisyRegistered) {
      try {
        unregisterReceiver(becomingNoisyReceiver)
      } catch (_: Throwable) {
      }
      noisyRegistered = false
    }
    coverExecutor.shutdownNow()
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

  private fun requestAudioFocus() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val req = audioFocusRequest ?: AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(
          AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
            .build()
        )
        .setOnAudioFocusChangeListener(audioFocusListener)
        .build()
        .also { audioFocusRequest = it }
      audioManager.requestAudioFocus(req)
    } else {
      @Suppress("DEPRECATION")
      audioManager.requestAudioFocus(
        audioFocusListener,
        AudioManager.STREAM_MUSIC,
        AudioManager.AUDIOFOCUS_GAIN
      )
    }
  }

  private fun abandonAudioFocus() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      audioFocusRequest?.let { audioManager.abandonAudioFocusRequest(it) }
    } else {
      @Suppress("DEPRECATION")
      audioManager.abandonAudioFocus(audioFocusListener)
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

  private fun syncMediaSession() {
    val metaBuilder = MediaMetadataCompat.Builder()
      .putString(MediaMetadataCompat.METADATA_KEY_TITLE, curTitle)
      .putString(MediaMetadataCompat.METADATA_KEY_ARTIST, curArtist)
      .putString(MediaMetadataCompat.METADATA_KEY_ALBUM, curAlbum)
      .putLong(MediaMetadataCompat.METADATA_KEY_DURATION, curDurationMs)
    curCoverBitmap?.let { bmp ->
      metaBuilder.putBitmap(MediaMetadataCompat.METADATA_KEY_ALBUM_ART, bmp)
    }
    mediaSession.setMetadata(metaBuilder.build())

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
        .setState(state, curPositionMs, speed)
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

    curCoverBitmap?.let { builder.setLargeIcon(it) }
    return builder.build()
  }

  private fun updateNotification() {
    val notif = buildNotification()
    val nm = getSystemService(NotificationManager::class.java)
    if (curPlaying) {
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

  private fun loadCoverAsync(urlStr: String) {
    val targetUrl = urlStr
    coverExecutor.execute {
      val bmp = try {
        val conn = (URL(targetUrl).openConnection() as HttpURLConnection).apply {
          connectTimeout = 8000
          readTimeout = 8000
          instanceFollowRedirects = true
        }
        conn.inputStream.use { input ->
          val raw = BitmapFactory.decodeStream(input)
          if (raw != null && (raw.width > 512 || raw.height > 512)) {
            Bitmap.createScaledBitmap(raw, 512, 512, true)
          } else {
            raw
          }
        }
      } catch (_: Throwable) {
        null
      }
      if (bmp != null) {
        mainHandler.post {
          if (targetUrl == curCoverUrl) {
            curCoverBitmap = bmp
            syncMediaSession()
            updateNotification()
          }
        }
      }
    }
  }
}
