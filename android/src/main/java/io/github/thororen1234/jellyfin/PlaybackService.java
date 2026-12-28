package io.github.thororen1234.jellyfin;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.media.AudioManager;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;

/**
 * Keeps the app alive with a network while a song plays and the app is not on the screen, and shows what plays in the
 * notification, on the lock screen and to the keys of a headset. The app itself plays, and it says what is on.
 */
public class PlaybackService extends Service {
    private static final int ID = 3;
    private static final String CHANNEL = "playback";
    /** The keys as the app knows them. */
    private static final int PLAY = 0, PAUSE = 1, NEXT = 2, PREVIOUS = 3, STOP = 4, SEEK = 5;
    private static final int LARGEST = 640;
    private static MediaSession session;
    private static Notification shown;
    private static PlaybackService running;
    /** Android ends an app that starts a service and does not show its notification, so it has to come even then. */
    private static boolean isOver;
    /** The service can start for a song that is paused. */
    private static boolean plays;
    private static String coverPath = "";
    private static Bitmap cover;
    /** Between two songs nothing else keeps the processor awake. */
    private PowerManager.WakeLock awake;

    /** Shows a song, or the same one with another state. Returns false if Android does not let the app start it now. */
    static synchronized boolean show(Context context, String title, String artist, String album, String path,
            String[] names, long duration, long position, float speed, boolean isPlaying, boolean hasPrevious,
            boolean hasNext) {
        isOver = false;
        plays = isPlaying;
        if (session == null) {
            session = new MediaSession(context, "playback");
            session.setCallback(new Keys(), new Handler(Looper.getMainLooper()));
            session.setSessionActivity(open(context));
        }
        if (!path.equals(coverPath)) {
            coverPath = path;
            cover = path.isEmpty() ? null : picture(path);
        }
        session.setMetadata(new MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
                .putString(MediaMetadata.METADATA_KEY_ALBUM, album)
                .putLong(MediaMetadata.METADATA_KEY_DURATION, duration)
                .putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, cover)
                .build());
        long actions = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE
                | PlaybackState.ACTION_STOP | PlaybackState.ACTION_SEEK_TO
                | (hasPrevious ? PlaybackState.ACTION_SKIP_TO_PREVIOUS : 0)
                | (hasNext ? PlaybackState.ACTION_SKIP_TO_NEXT : 0);
        int state = isPlaying ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
        session.setPlaybackState(new PlaybackState.Builder()
                .setActions(actions)
                .setState(state, position, isPlaying ? speed : 0)
                .build());
        session.setActive(true);
        NotificationManager notices = context.getSystemService(NotificationManager.class);
        notices.createNotificationChannel(
                new NotificationChannel(CHANNEL, names[0], NotificationManager.IMPORTANCE_LOW));
        Notification.Builder notice = new Notification.Builder(context, CHANNEL)
                .setSmallIcon(android.R.drawable.ic_media_play)
                .setContentTitle(title)
                .setContentText(artist)
                .setLargeIcon(cover)
                .setShowWhen(false)
                .setOngoing(isPlaying)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setContentIntent(open(context))
                .setDeleteIntent(press(context, STOP));
        int count = 0;
        if (hasPrevious) {
            notice.addAction(button(context, PREVIOUS, android.R.drawable.ic_media_previous, names[1]));
            count++;
        }
        notice.addAction(isPlaying
                ? button(context, PAUSE, android.R.drawable.ic_media_pause, names[2])
                : button(context, PLAY, android.R.drawable.ic_media_play, names[3]));
        count++;
        if (hasNext) {
            notice.addAction(button(context, NEXT, android.R.drawable.ic_media_next, names[4]));
            count++;
        }
        int[] compact = new int[count];
        for (int n = 0; n < count; n++) compact[n] = n;
        notice.setStyle(new Notification.MediaStyle()
                .setMediaSession(session.getSessionToken())
                .setShowActionsInCompactView(compact));
        shown = notice.build();
        if (running != null) {
            running.keepAwake(plays);
            notices.notify(ID, shown);
            return true;
        }
        try {
            context.startForegroundService(new Intent(context, PlaybackService.class));
            return true;
        } catch (IllegalStateException error) {
            // Since Android 12 only an app on the screen may start it. The app asks again.
            return false;
        }
    }

    /** Nothing plays any more. */
    static synchronized void end() {
        isOver = true;
        if (session != null) session.release();
        session = null;
        cover = null;
        coverPath = "";
        if (running != null) running.stop();
    }

    private static Bitmap picture(String path) {
        BitmapFactory.Options options = new BitmapFactory.Options();
        options.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(path, options);
        int side = Math.max(options.outWidth, options.outHeight);
        options.inJustDecodeBounds = false;
        options.inSampleSize = Math.max(1, Integer.highestOneBit(side / LARGEST));
        return BitmapFactory.decodeFile(path, options);
    }

    private static PendingIntent open(Context context) {
        Intent intent = new Intent(context, MainActivity.class).setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE);
    }

    private static Notification.Action button(Context context, int key, int icon, String name) {
        return new Notification.Action.Builder(
                android.graphics.drawable.Icon.createWithResource(context, icon), name, press(context, key)).build();
    }

    private static PendingIntent press(Context context, int key) {
        Intent intent = new Intent(context, PlaybackService.class).setAction("press").putExtra("key", key);
        return PendingIntent.getService(context, key, intent, PendingIntent.FLAG_IMMUTABLE);
    }

    /** What the lock screen, a headset, a watch or a car sends. */
    private static class Keys extends MediaSession.Callback {
        @Override
        public void onPlay() {
            pressed(PLAY, 0);
        }

        @Override
        public void onPause() {
            pressed(PAUSE, 0);
        }

        @Override
        public void onSkipToNext() {
            pressed(NEXT, 0);
        }

        @Override
        public void onSkipToPrevious() {
            pressed(PREVIOUS, 0);
        }

        @Override
        public void onStop() {
            pressed(STOP, 0);
        }

        @Override
        public void onSeekTo(long position) {
            pressed(SEEK, position);
        }
    }

    private static native void pressed(int key, long position);

    /** The headphones are out, and the song would go on aloud. */
    private final BroadcastReceiver unplugged = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            pressed(PAUSE, 0);
        }
    };

    @Override
    public void onCreate() {
        awake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "kasafin:playback");
        awake.setReferenceCounted(false);
        IntentFilter filter = new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY);
        registerReceiver(unplugged, filter);
    }

    private void keepAwake(boolean isPlaying) {
        if (isPlaying) {
            awake.acquire();
        } else {
            awake.release();
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        synchronized (PlaybackService.class) {
            // A notification that is left over from another process has nothing to play.
            if (shown == null) {
                stopSelf();
                return START_NOT_STICKY;
            }
            if (intent != null && "press".equals(intent.getAction())) {
                pressed(intent.getIntExtra("key", PLAY), 0);
                if (running != null) return START_NOT_STICKY;
            }
            running = this;
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(ID, shown, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            } else {
                startForeground(ID, shown);
            }
            keepAwake(plays);
            // The song has ended while the service was on its way.
            if (isOver) stop();
        }
        return START_NOT_STICKY;
    }

    private void stop() {
        running = null;
        keepAwake(false);
        stopForeground(true);
        stopSelf();
    }

    @Override
    public void onDestroy() {
        synchronized (PlaybackService.class) {
            if (running == this) running = null;
        }
        keepAwake(false);
        unregisterReceiver(unplugged);
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
