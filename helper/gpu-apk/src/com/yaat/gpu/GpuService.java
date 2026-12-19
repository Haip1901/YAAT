package com.yaat.gpu;

import android.app.Service;
import android.content.Intent;
import android.os.IBinder;
import android.os.SystemClock;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileReader;
import java.io.FileWriter;

/**
 * Started by YAAT through `am startservice -n com.yaat.gpu/.GpuService --ei ms 1000` while the hardware
 * monitor is open. Every period it reads the GPU clock (a file the shell may not read but an old-target
 * app may) and writes it to <external files dir>/<name of the sysfs file>, which YAAT's shell loop reads.
 * It stops by itself ten minutes after the last start (YAAT starts it again every few minutes) so a
 * crashed YAAT never leaves it running.
 *
 * Keep the file layout in sync with crates/toolkit-core/src/gpuapk.rs.
 */
public class GpuService extends Service {
    private static final long LEASE_MS = 10 * 60 * 1000;
    private static final String[] PATHS = {
        "/sys/class/kgsl/kgsl-3d0/gpuclk",
        "/sys/class/kgsl/kgsl-3d0/devfreq/cur_freq",
        "/sys/class/kgsl/kgsl-3d0/clock_mhz",
        "/sys/devices/platform/kgsl-3d0.0/kgsl/kgsl-3d0/gpuclk",
        "/sys/devices/platform/soc/3d00000.qcom,kgsl-3d0/kgsl/kgsl-3d0/gpuclk",
        "/sys/devices/soc.0/1c00000.qcom,kgsl-3d0/kgsl/kgsl-3d0/gpuclk",
        "/sys/devices/soc.0/fdb00000.qcom,kgsl-3d0/kgsl/kgsl-3d0/gpuclk",
        "/sys/devices/fdb00000.qcom,kgsl-3d0/kgsl/kgsl-3d0/gpuclk",
    };

    private volatile boolean running;
    private volatile long periodMs = 1000;
    private volatile long deadline;
    private Thread worker;

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        long ms = intent == null ? 1000 : intent.getIntExtra("ms", 1000);
        periodMs = Math.max(250, Math.min(10000, ms));
        deadline = SystemClock.elapsedRealtime() + LEASE_MS;
        if (!running) {
            running = true;
            worker = new Thread(new Runnable() {
                @Override
                public void run() {
                    loop();
                }
            }, "yaat-gpu");
            worker.start();
        }
        return START_NOT_STICKY;
    }

    private void loop() {
        File dir = getExternalFilesDir(null);
        if (dir == null) {
            stopSelf();
            return;
        }
        clear(dir);
        while (running && SystemClock.elapsedRealtime() < deadline) {
            for (String p : PATHS) {
                String v = read(p);
                if (v != null) {
                    write(dir, new File(p).getName(), v);
                    break;
                }
            }
            try {
                Thread.sleep(periodMs);
            } catch (InterruptedException e) {
                break;
            }
        }
        running = false;
        clear(dir);
        stopSelf();
    }

    private static String read(String path) {
        try (BufferedReader r = new BufferedReader(new FileReader(path))) {
            String line = r.readLine();
            return line == null ? null : line.trim();
        } catch (Throwable t) {
            return null;
        }
    }

    /** Written next to the target and renamed so the shell never reads a half-written file. */
    private static void write(File dir, String name, String value) {
        try {
            File tmp = new File(dir, name + ".tmp");
            try (FileWriter w = new FileWriter(tmp)) {
                w.write(value + "\n");
            }
            tmp.renameTo(new File(dir, name));
        } catch (Throwable ignored) {
        }
    }

    private static void clear(File dir) {
        File[] files = dir.listFiles();
        if (files != null) {
            for (File f : files) {
                f.delete();
            }
        }
    }

    @Override
    public void onDestroy() {
        running = false;
        if (worker != null) worker.interrupt();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
