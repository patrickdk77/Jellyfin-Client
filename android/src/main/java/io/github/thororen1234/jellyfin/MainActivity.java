package io.github.thororen1234.jellyfin;

import android.app.DownloadManager;
import android.database.Cursor;
import android.graphics.PixelFormat;
import android.graphics.Region;
import android.net.Uri;
import android.os.Bundle;
import android.os.Environment;
import android.view.Gravity;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import dev.gpui.mobile.GpuiInputActivity;
import java.io.File;

public class MainActivity extends GpuiInputActivity {
    private SurfaceView video;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // NativeActivity asks for a format without alpha, which would hide the video behind the window.
        getWindow().setFormat(PixelFormat.TRANSLUCENT);
    }

    public void showVideo(int width, int height) {
        runOnUiThread(() -> {
            FrameLayout.LayoutParams size = new FrameLayout.LayoutParams(width, height, Gravity.CENTER);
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

    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
    }

    /** Android would end the activity, and the app cannot start a second one in the same process. */
    @Override
    public void onBackPressed() {
        moveTaskToBack(true);
    }
}
