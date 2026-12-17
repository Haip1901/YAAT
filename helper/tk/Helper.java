package tk;

import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.os.Looper;

import java.io.BufferedOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;

/**
 * Runs on the device through app_process (no install, no root):
 *   CLASSPATH=/data/local/tmp/tk-xxxx.dex app_process /system/bin tk.Helper --size 96 pkg1 pkg2 ...
 * For every package writes its label and an icon rendered by Android itself
 * (so adaptive and vector icons are correct) as a framed binary stream.
 *
 * Frames (big endian):
 *   'I' u16 len + pkg, u16 len + label, u32 len + png, u16 len + versionName, i64 apkBytes, i64 totalBytes
 *       (apkBytes = all APK files of the app; totalBytes = apk + data + cache, -1 when Android refuses to tell)
 *   'S' u16 len + pkg, u32 len + text   (--scan: "key\tvalue\n" lines, see emitScan)
 *   'E' u16 len + pkg, u16 len + message
 *   'Z' end
 * Keep in sync with crates/toolkit-core/src/helper.rs.
 */
public final class Helper {
    // PackageManager.MATCH_UNINSTALLED_PACKAGES: also resolve apps removed for the current user.
    private static final int MATCH_UNINSTALLED = 0x00002000;

    public static void main(String[] args) throws Exception {
        int size = 96;
        boolean scan = false;
        boolean labelsOnly = false;
        java.util.ArrayList<String> packages = new java.util.ArrayList<>();
        for (int i = 0; i < args.length; i++) {
            if ("--size".equals(args[i]) && i + 1 < args.length) {
                size = Integer.parseInt(args[++i]);
            } else if ("--scan".equals(args[i])) {
                scan = true;
            } else if ("--labels".equals(args[i])) {
                labelsOnly = true;
            } else {
                packages.add(args[i]);
            }
        }

        // app_process is not forked from zygote, so android.graphics.Typeface has not been initialised.
        // Icons that draw text (calendar/clock) would then abort the whole process natively with
        // "src == nullptr && gDefaultTypeface == nullptr". Touching the class runs its static init.
        if (!scan && !labelsOnly) {
            try {
                Class.forName("android.graphics.Typeface");
                android.graphics.Typeface.defaultFromStyle(0);
            } catch (Throwable ignored) {
            }
        }

        PackageManager pm = packageManager();
        DataOutputStream out = new DataOutputStream(new BufferedOutputStream(System.out, 1 << 16));

        for (String pkg : packages) {
            try {
                if (scan) {
                    emitScan(out, pm, pkg);
                    out.flush();
                    continue;
                }
                ApplicationInfo info = pm.getApplicationInfo(pkg, MATCH_UNINSTALLED);
                CharSequence label = info.loadLabel(pm);
                byte[] png = new byte[0];
                if (!labelsOnly) {
                    try {
                        png = render(info.loadIcon(pm), size);
                    } catch (Throwable t) {
                        png = new byte[0]; // keep the real name even when the icon cannot be drawn
                    }
                }
                out.writeByte('I');
                writeStr(out, pkg);
                writeStr(out, label == null ? pkg : label.toString());
                out.writeInt(png.length);
                out.write(png);
                writeMeta(out, pm, pkg, info);
            } catch (Throwable t) {
                out.writeByte('E');
                writeStr(out, pkg);
                writeStr(out, String.valueOf(t));
            }
            out.flush(); // so a native abort on the next package loses nothing already produced
        }
        out.writeByte('Z');
        out.flush();
        System.exit(0); // the main looper thread would otherwise keep the process alive
    }

    /** versionName + sizes. Never throws: missing values become "" / -1. */
    private static void writeMeta(DataOutputStream out, PackageManager pm, String pkg, ApplicationInfo info) throws IOException {
        String version = "";
        try {
            PackageInfo pi = pm.getPackageInfo(pkg, MATCH_UNINSTALLED);
            if (pi.versionName != null) version = pi.versionName;
        } catch (Throwable ignored) {
        }
        writeStr(out, version);
        long apk = apkBytes(info);
        out.writeLong(apk);
        out.writeLong(totalBytes(pkg, apk));
    }

    private static long apkBytes(ApplicationInfo info) {
        long sum = 0;
        try {
            if (info.sourceDir != null) sum += new java.io.File(info.sourceDir).length();
            if (info.splitSourceDirs != null) {
                for (String d : info.splitSourceDirs) sum += new java.io.File(d).length();
            }
        } catch (Throwable ignored) {
        }
        return sum;
    }

    private static Object storageStats;
    private static boolean storageStatsTried;

    /**
     * apk + data + cache via StorageStatsManager (hidden behind reflection: not in the API 23 jar the
     * helper is compiled against). The shell user may be refused on some builds: then -1.
     */
    private static long totalBytes(String pkg, long apk) {
        try {
            if (!storageStatsTried) {
                storageStatsTried = true;
                Class<?> at = Class.forName("android.app.ActivityThread");
                Object thread = at.getMethod("systemMain").invoke(null);
                Context ctx = (Context) at.getMethod("getSystemContext").invoke(thread);
                storageStats = ctx.getSystemService("storagestats");
            }
            if (storageStats == null) return -1;
            java.util.UUID defaultUuid = java.util.UUID.fromString("41217664-9172-527a-b3d5-edabb50a7d69");
            Object st = storageStats.getClass()
                    .getMethod("queryStatsForPackage", java.util.UUID.class, String.class, android.os.UserHandle.class)
                    .invoke(storageStats, defaultUuid, pkg, android.os.Process.myUserHandle());
            Class<?> c = st.getClass();
            long app = (Long) c.getMethod("getAppBytes").invoke(st);
            long data = (Long) c.getMethod("getDataBytes").invoke(st);
            long cache = (Long) c.getMethod("getCacheBytes").invoke(st);
            // getDataBytes already includes the cache; getAppBytes is the code. Keep the larger apk figure.
            return Math.max(app, apk) + data;
        } catch (Throwable t) {
            return -1;
        }
    }

    private static void kv(StringBuilder sb, String key, Object value) {
        String v = value == null ? "" : String.valueOf(value).replace('\t', ' ').replace('\n', ' ');
        sb.append(key).append('\t').append(v).append('\n');
    }

    private static String names(android.content.pm.ComponentInfo[] items) {
        if (items == null) return "";
        StringBuilder sb = new StringBuilder();
        for (android.content.pm.ComponentInfo c : items) {
            if (sb.length() > 0) sb.append(',');
            sb.append(c.name);
        }
        return sb.toString();
    }

    /** Everything the adware scanner needs about one package, as tab-separated lines. */
    private static void emitScan(DataOutputStream out, PackageManager pm, String pkg) throws Exception {
        int flags = PackageManager.GET_ACTIVITIES | PackageManager.GET_RECEIVERS
                | PackageManager.GET_SERVICES | PackageManager.GET_PERMISSIONS | MATCH_UNINSTALLED;
        PackageInfo pi = pm.getPackageInfo(pkg, flags);
        ApplicationInfo ai = pi.applicationInfo;
        StringBuilder sb = new StringBuilder();
        kv(sb, "label", ai.loadLabel(pm));
        kv(sb, "targetSdk", ai.targetSdkVersion);
        kv(sb, "versionName", pi.versionName);
        kv(sb, "versionCode", pi.versionCode);
        kv(sb, "firstInstall", pi.firstInstallTime);
        kv(sb, "installer", pm.getInstallerPackageName(pkg));
        Intent launch = pm.getLaunchIntentForPackage(pkg);
        kv(sb, "launcher", launch == null ? "" : (launch.getComponent() == null ? "?" : launch.getComponent().getClassName()));
        kv(sb, "system", (ai.flags & ApplicationInfo.FLAG_SYSTEM) != 0 ? "1" : "0");
        StringBuilder perms = new StringBuilder();
        if (pi.requestedPermissions != null) {
            for (String p : pi.requestedPermissions) {
                if (perms.length() > 0) perms.append(',');
                perms.append(p);
            }
        }
        kv(sb, "perms", perms);
        kv(sb, "activities", names(pi.activities));
        kv(sb, "services", names(pi.services));
        kv(sb, "receivers", names(pi.receivers));
        byte[] body = sb.toString().getBytes(StandardCharsets.UTF_8);
        out.writeByte('S');
        writeStr(out, pkg);
        out.writeInt(body.length);
        out.write(body);
    }

    /** systemMain() gives a system Context without needing an installed app. Hidden API, hence reflection. */
    private static PackageManager packageManager() throws Exception {
        if (Looper.getMainLooper() == null) {
            Looper.prepareMainLooper();
        }
        Class<?> at = Class.forName("android.app.ActivityThread");
        Object thread = at.getMethod("systemMain").invoke(null);
        Context ctx = (Context) at.getMethod("getSystemContext").invoke(thread);
        return ctx.getPackageManager();
    }

    private static byte[] render(Drawable d, int size) throws IOException {
        Bitmap bmp = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(bmp);
        d.setBounds(0, 0, size, size);
        d.draw(canvas);
        ByteArrayOutputStream bos = new ByteArrayOutputStream(8192);
        bmp.compress(Bitmap.CompressFormat.PNG, 100, bos);
        bmp.recycle();
        return bos.toByteArray();
    }

    private static void writeStr(DataOutputStream out, String s) throws IOException {
        byte[] b = s.getBytes(StandardCharsets.UTF_8);
        int n = Math.min(b.length, 0xFFFF);
        out.writeShort(n);
        out.write(b, 0, n);
    }
}
