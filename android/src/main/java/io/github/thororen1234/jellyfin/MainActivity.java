package io.github.thororen1234.jellyfin;

import android.app.DownloadManager;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.graphics.Color;
import android.graphics.PixelFormat;
import android.graphics.Region;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.net.ConnectivityManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.os.storage.StorageManager;
import android.os.storage.StorageVolume;
import android.provider.Settings;
import android.view.Gravity;
import android.view.InputDevice;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.FrameLayout;
import dev.gpui.mobile.GpuiInputActivity;
import java.io.File;

public class MainActivity extends GpuiInputActivity {
    private SurfaceView video;
    private AudioFocusRequest sound;
    /** The rotation before {@code turn}, and how wide the narrower side of the screen was. */
    private int before;
    private int width;
    /** The screen that does not turn has this width. The other one of a foldable phone can. */
    private volatile int stuckWidth;
    private final Runnable checkTurn = this::checkTurn;
    private static final int NO_BARS = View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
            | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION;
    /** What the window shows of the bars of the system. A phone shows them over its pages. */
    private int bars = NO_BARS;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // NativeActivity asks for a format without alpha, which would hide the video behind the window.
        getWindow().setFormat(PixelFormat.TRANSLUCENT);
        // The page is behind the bars of the system and leaves room for them.
        getWindow().setStatusBarColor(Color.TRANSPARENT);
        getWindow().setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= 29) getWindow().setNavigationBarContrastEnforced(false);
        if (Build.VERSION.SDK_INT >= 30) {
            WindowManager.LayoutParams window = getWindow().getAttributes();
            window.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            getWindow().setAttributes(window);
        }
        // Android tells a NativeActivity nothing about a bar that comes or goes.
        getWindow().getDecorView().setOnApplyWindowInsetsListener((view, insets) -> {
            insetsChanged();
            return view.onApplyWindowInsets(insets);
        });
    }

    @Override
    public void onConfigurationChanged(Configuration configuration) {
        super.onConfigurationChanged(configuration);
        configurationChanged();
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        // The app is off the list of the last ones. Android keeps a process that plays, but the app cannot start in it
        // a second time.
        if (isFinishing()) Process.killProcess(Process.myPid());
    }

    private static native void configurationChanged();

    private static native void insetsChanged();

    /** {@code shift} is how far the middle of the video is below the one of the window. */
    public void showVideo(int width, int height, int shift) {
        runOnUiThread(() -> {
            FrameLayout.LayoutParams size = new FrameLayout.LayoutParams(width, height, Gravity.CENTER);
            size.topMargin = shift;
            if (video != null) {
                video.setLayoutParams(size);
                return;
            }
            video = new SurfaceView(this) {
                // Android would cut the controls away above the video.
                @Override
                public boolean gatherTransparentRegion(Region region) {
                    return false;
                }
            };
            video.getHolder().addCallback(new SurfaceHolder.Callback() {
                @Override
                public void surfaceCreated(SurfaceHolder holder) {
                    videoSurface(holder.getSurface());
                }

                @Override
                public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
                    videoSize(width, height);
                }

                @Override
                public void surfaceDestroyed(SurfaceHolder holder) {
                    videoSurface(null);
                }
            });
            addContentView(video, size);
        });
    }

    public void hideVideo() {
        runOnUiThread(() -> {
            if (video != null) ((ViewGroup) video.getParent()).removeView(video);
            video = null;
        });
    }

    private static native void videoSurface(Surface surface);

    private static native void videoSize(int width, int height);

    /** Asks the other apps to be quiet, or lets them play again. After a short sound they go on by themselves. */
    public void takeSound(boolean wanted, boolean isShort) {
        AudioManager audio = getSystemService(AudioManager.class);
        if (sound != null) audio.abandonAudioFocusRequest(sound);
        sound = null;
        if (!wanted) return;
        int gain = isShort ? AudioManager.AUDIOFOCUS_GAIN_TRANSIENT : AudioManager.AUDIOFOCUS_GAIN;
        sound = new AudioFocusRequest.Builder(gain)
                .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build())
                .setOnAudioFocusChangeListener(MainActivity::soundChanged, new Handler(Looper.getMainLooper()))
                .build();
        audio.requestAudioFocus(sound);
    }

    private static native void soundChanged(int change);

    /** Saves a file in the public folder Downloads. Returns false if it is there already or on its way. */
    public boolean download(String address, String authorization, String name) {
        File folder = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS);
        File file = new File(folder, name);
        DownloadManager downloads = (DownloadManager) getSystemService(DOWNLOAD_SERVICE);
        if (file.exists() || isOnItsWay(downloads, name)) return false;
        DownloadManager.Request request = new DownloadManager.Request(Uri.parse(address))
                .setTitle(name)
                .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
                .setDestinationUri(Uri.fromFile(file));
        if (!authorization.isEmpty()) request.addRequestHeader("Authorization", authorization);
        downloads.enqueue(request);
        return true;
    }

    /** A file that waits for its turn does not exist yet. */
    private static boolean isOnItsWay(DownloadManager downloads, String name) {
        DownloadManager.Query query = new DownloadManager.Query().setFilterByStatus(DownloadManager.STATUS_PENDING
                | DownloadManager.STATUS_RUNNING | DownloadManager.STATUS_PAUSED);
        try (Cursor files = downloads.query(query)) {
            while (files != null && files.moveToNext()) {
                int title = files.getColumnIndexOrThrow(DownloadManager.COLUMN_TITLE);
                if (name.equals(files.getString(title))) return true;
            }
        }
        return false;
    }

    /** Whether the network costs money, or -1 without one. */
    public int networkCost() {
        ConnectivityManager networks = getSystemService(ConnectivityManager.class);
        if (networks.getActiveNetwork() == null) return -1;
        return networks.isActiveNetworkMetered() ? 1 : 0;
    }

    /** The disks that can be taken out: path, name and whether it is there now, one after the other in lines. */
    public String downloadPlaces() {
        StringBuilder places = new StringBuilder();
        StorageManager storage = getSystemService(StorageManager.class);
        File[] folders = getExternalFilesDirs(null);
        for (int n = 1; n < folders.length; n++) {
            if (folders[n] == null) continue;
            StorageVolume volume = storage.getStorageVolume(folders[n]);
            String name = volume == null ? folders[n].getPath() : volume.getDescription(this);
            places.append(folders[n].getPath()).append('\n').append(name).append('\n');
        }
        return places.toString();
    }

    /** Android asks the user once. Without the permission the downloads work, only nothing is shown. */
    public void askForNotices() {
        String permission = "android.permission.POST_NOTIFICATIONS";
        if (Build.VERSION.SDK_INT < 33 || checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) return;
        runOnUiThread(() -> requestPermissions(new String[] {permission}, 1));
    }

    public void showDownloads(String channel, String title, String text, String stop, int percent, boolean isFree) {
        DownloadJob.show(this, channel, title, text, stop, percent, isFree);
    }

    /** Shows a song that plays or waits. Returns false if Android does not allow it now. */
    public boolean showPlayback(String title, String artist, String album, String cover, String channel,
            String previous, String pause, String play, String next, long duration, long position, float speed,
            boolean isPlaying, boolean hasPrevious, boolean hasNext) {
        String[] names = {channel, previous, pause, play, next};
        return PlaybackService.show(this, title, artist, album, cover, names, duration, position, speed, isPlaying,
                hasPrevious, hasNext);
    }

    public void endPlayback() {
        PlaybackService.end();
    }

    public void endDownloads(String title, String text) {
        DownloadJob.end(this, title, text);
    }

    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) getWindow().getDecorView().setSystemUiVisibility(bars);
    }

    /** Shows the status bar and the line at the bottom. Over a light page their signs are dark. */
    public void showBars(boolean status, boolean line, boolean isLight) {
        int light = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
        int shown = NO_BARS & ~(status ? View.SYSTEM_UI_FLAG_FULLSCREEN : 0)
                & ~(line ? View.SYSTEM_UI_FLAG_HIDE_NAVIGATION : 0) | (isLight ? light : 0);
        runOnUiThread(() -> {
            bars = shown;
            getWindow().getDecorView().setSystemUiVisibility(bars);
        });
    }

    /** The brightness that the user has set in the system. */
    public float brightness() {
        return Settings.System.getInt(getContentResolver(), Settings.System.SCREEN_BRIGHTNESS, 128) / 255f;
    }

    /** Changes the brightness of this window only. -1 is the one of the system. */
    public void setBrightness(float level) {
        runOnUiThread(() -> {
            WindowManager.LayoutParams window = getWindow().getAttributes();
            window.screenBrightness = level;
            getWindow().setAttributes(window);
        });
    }

    public float volume() {
        AudioManager audio = getSystemService(AudioManager.class);
        return audio.getStreamVolume(AudioManager.STREAM_MUSIC)
                / (float) audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC);
    }

    public void setVolume(float level) {
        AudioManager audio = getSystemService(AudioManager.class);
        int step = Math.round(level * audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC));
        audio.setStreamVolume(AudioManager.STREAM_MUSIC, step, 0);
    }

    /**
     * Turns the screen. Many tablets do not turn it for an app. They only give the app a smaller window, and then it
     * gets the whole screen back.
     */
    public void turn(int orientation) {
        runOnUiThread(() -> {
            // The app can ask twice before it knows its new size.
            if (orientation == getRequestedOrientation()) return;
            View view = getWindow().getDecorView();
            view.removeCallbacks(checkTurn);
            // The smaller window has another width.
            if (getRequestedOrientation() == ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) width = narrowSide();
            before = getWindowManager().getDefaultDisplay().getRotation();
            setRequestedOrientation(orientation);
            if (orientation != ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED) view.postDelayed(checkTurn, 1000);
        });
    }

    private void checkTurn() {
        // While another app is in front, the screen turns for that one.
        if (!hasWindowFocus() || getWindowManager().getDefaultDisplay().getRotation() != before) return;
        stuckWidth = width;
        setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED);
    }

    private int narrowSide() {
        return getResources().getConfiguration().smallestScreenWidthDp;
    }

    /** Whether a gamepad or a keyboard with letters is connected. The one on the screen does not count. */
    public boolean hasKeys() {
        for (int id : InputDevice.getDeviceIds()) {
            InputDevice device = InputDevice.getDevice(id);
            if (device == null || device.isVirtual()) {
                continue;
            }
            boolean isGamepad = device.supportsSource(InputDevice.SOURCE_GAMEPAD);
            if (isGamepad || device.getKeyboardType() == InputDevice.KEYBOARD_TYPE_ALPHABETIC) {
                return true;
            }
        }
        return false;
    }

    /**
     * Whether the screen stays as it is when the user turns the phone, and {@code turn} can change that. Beside another
     * app the window has the shape that the user gives it.
     */
    public boolean isRotationLocked() {
        return narrowSide() != stuckWidth && !isInMultiWindowMode()
                && Settings.System.getInt(getContentResolver(), Settings.System.ACCELEROMETER_ROTATION, 1) == 0;
    }

    /** Android would end the activity, and the app cannot start a second one in the same process. */
    @Override
    public void onBackPressed() {
        moveTaskToBack(true);
    }
}
