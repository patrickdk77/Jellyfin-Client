package io.github.thororen1234.jellyfin;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.app.job.JobInfo;
import android.app.job.JobParameters;
import android.app.job.JobScheduler;
import android.app.job.JobService;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.os.Build;
import android.os.IBinder;

/**
 * Keeps the app alive with a network while it downloads and another app is on the screen. The app itself does the work.
 * Since Android 14 that is a job that the user has started, and before that a service with a notification.
 */
public class DownloadJob extends JobService {
    private static final int ID = 1;
    private static final int READY = 2;
    private static final String CHANNEL = "downloads";
    private static DownloadJob running;
    private static JobParameters parameters;
    private static Notification shown;
    private static boolean isWanted;
    private static String channelName = CHANNEL;
    private static boolean wantsFree;

    /** Shows how far the downloads are, and starts the job if it does not run. */
    static synchronized void show(Context context, String channel, String title, String text, String stop,
            int percent, boolean isFree) {
        channelName = channel;
        Notification.Builder builder = builder(context)
                .setContentTitle(title)
                .setContentText(text)
                .setOnlyAlertOnce(true)
                .setOngoing(true)
                .setProgress(100, Math.max(percent, 0), percent < 0)
                .setContentIntent(open(context))
                .addAction(new Notification.Action.Builder(null, stop, stopIntent(context)).build());
        shown = builder.build();
        if (isWanted && (wantsFree == isFree || Build.VERSION.SDK_INT < 34)) {
            if (running != null || Build.VERSION.SDK_INT < 34) {
                context.getSystemService(NotificationManager.class).notify(ID, shown);
            }
            return;
        }
        if (Build.VERSION.SDK_INT < 34) {
            try {
                context.startForegroundService(new Intent(context, Holder.class));
                isWanted = true;
            } catch (IllegalStateException error) {
                // Only an app on the screen may start it. The app asks again until it works.
            }
            return;
        }
        NetworkRequest.Builder network = new NetworkRequest.Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET);
        if (isFree) network.addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
        JobInfo job = new JobInfo.Builder(ID, new ComponentName(context, DownloadJob.class))
                .setUserInitiated(true)
                .setRequiredNetwork(network.build())
                .setEstimatedNetworkBytes(JobInfo.NETWORK_BYTES_UNKNOWN, JobInfo.NETWORK_BYTES_UNKNOWN)
                .build();
        // It only works while the app is on the screen. The app asks again until it does. A job with another network goes.
        wantsFree = isFree;
        isWanted = context.getSystemService(JobScheduler.class).schedule(job) == JobScheduler.RESULT_SUCCESS;
    }

    /** Nothing loads any more. A title for the notification says what has come. */
    static synchronized void end(Context context, String title, String text) {
        if (Build.VERSION.SDK_INT < 34) {
            context.stopService(new Intent(context, Holder.class));
        } else if (running != null) {
            running.jobFinished(parameters, false);
            running = null;
        } else if (isWanted) {
            context.getSystemService(JobScheduler.class).cancel(ID);
        }
        isWanted = false;
        NotificationManager notices = context.getSystemService(NotificationManager.class);
        notices.cancel(ID);
        if (title.isEmpty()) return;
        notices.notify(READY, builder(context)
                .setContentTitle(title)
                .setContentText(text)
                .setAutoCancel(true)
                .setContentIntent(open(context))
                .build());
    }

    private static Notification.Builder builder(Context context) {
        NotificationChannel channel =
                new NotificationChannel(CHANNEL, channelName, NotificationManager.IMPORTANCE_LOW);
        context.getSystemService(NotificationManager.class).createNotificationChannel(channel);
        return new Notification.Builder(context, CHANNEL).setSmallIcon(android.R.drawable.stat_sys_download);
    }

    private static PendingIntent open(Context context) {
        Intent intent = new Intent(context, MainActivity.class).setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE);
    }

    private static PendingIntent stopIntent(Context context) {
        Intent intent = new Intent(context, Holder.class).setAction("stop");
        return PendingIntent.getService(context, 0, intent, PendingIntent.FLAG_IMMUTABLE);
    }

    @Override
    public boolean onStartJob(JobParameters started) {
        synchronized (DownloadJob.class) {
            // Android can start the job in a new process, in which the app does not run. It goes on when the user opens it.
            if (!isWanted) return false;
            running = this;
            parameters = started;
            setNotification(started, ID, shown, JobService.JOB_END_NOTIFICATION_POLICY_REMOVE);
            return true;
        }
    }

    /** The network is gone or the user has ended it. Android starts the job again when the network is back. */
    @Override
    public boolean onStopJob(JobParameters stopped) {
        synchronized (DownloadJob.class) {
            running = null;
            boolean isByUser = Build.VERSION.SDK_INT >= 31 && stopped.getStopReason() == JobParameters.STOP_REASON_USER;
            if (isByUser) {
                isWanted = false;
                stopDownloads();
            }
            return isWanted;
        }
    }

    static native void stopDownloads();

    /** The service for older versions, and the button of the notification for all. */
    public static class Holder extends Service {
        @Override
        public int onStartCommand(Intent intent, int flags, int id) {
            if (intent != null && "stop".equals(intent.getAction())) {
                stopDownloads();
                if (Build.VERSION.SDK_INT >= 34) stopSelf();
            } else if (shown != null && Build.VERSION.SDK_INT < 34) {
                if (Build.VERSION.SDK_INT >= 29) {
                    startForeground(ID, shown, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
                } else {
                    startForeground(ID, shown);
                }
            }
            return START_NOT_STICKY;
        }

        @Override
        public IBinder onBind(Intent intent) {
            return null;
        }
    }
}
