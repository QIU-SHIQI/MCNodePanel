package com.mcserver.node;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.os.Build;
import android.os.IBinder;

/**
 * 0.2.6：前台服务，仅负责把应用进程挂在「前台服务」优先级上，
 * 降低 Horizon 服务端在后台被系统回收的概率。
 *
 * 服务端进程本身仍由 MainActivity 拉起并管理（面板控制台需要读写它的 stdin/stdout），
 * 这里不做进程托管，避免两处同时管理导致端口冲突。
 */
public class NodeService extends Service {
    private static final String CHANNEL = "mcnode";
    private static final int NOTIFICATION_ID = 1;

    @Override
    public void onCreate() {
        super.onCreate();
        createChannel();
        startForeground(NOTIFICATION_ID, buildNotification());
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        // 被系统回收后由 START_STICKY 重建：保持前台状态即可，服务端重拉由界面层的监控线程负责。
        startForeground(NOTIFICATION_ID, buildNotification());
        return START_STICKY;
    }

    private void createChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationChannel channel = new NotificationChannel(
                    CHANNEL, "MC Node 面板", NotificationManager.IMPORTANCE_LOW);
            channel.setDescription("MC Node 面板：节点与服务端运行状态");
            NotificationManager manager =
                    (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (manager != null) {
                manager.createNotificationChannel(channel);
            }
        }
    }

    private Notification buildNotification() {
        Intent intent = new Intent(this, MainActivity.class);
        PendingIntent pending = PendingIntent.getActivity(this, 0, intent,
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Notification.Builder builder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(this, CHANNEL)
                : new Notification.Builder(this);
        return builder
                .setSmallIcon(android.R.drawable.ic_dialog_info)
                .setContentTitle("MC Node 面板")
                .setContentText("节点面板常驻，控制台保持在线")
                .setContentIntent(pending)
                .setOngoing(true)
                .build();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
