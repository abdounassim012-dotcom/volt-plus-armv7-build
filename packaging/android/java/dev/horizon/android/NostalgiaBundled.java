package dev.horizon.android;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.util.Log;
import android.widget.Toast;

import org.json.JSONObject;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Plays the dashboard's bundled {@code 1.8.9} selection.
 *
 * <p>This is the one place in Volt Plus that installs another app, and it only ever installs the
 * exact official Nostalgia Android 1.0.5 APK bundled in this app's assets
 * ({@code assets/nostalgia-android-1.0.5.apk}, staged unmodified and verified by
 * {@code tools/fetch_nostalgia_apk.py} at build time). Nothing is downloaded on the phone: the
 * asset is copied to the cache, its SHA-256 and size must match the pinned release digest, and
 * only then is it handed to Android's {@link PackageInstaller}.
 *
 * <p>The installed app is never opened through its launcher entry. Instead its game activity is
 * resolved from the package manager at runtime (the non-launcher activity, preferring a
 * NativeActivity/GameActivity host by name and its {@code android.app.lib_name} meta-data) and
 * started directly with direct-play extras selecting the {@value #GAME_LINE} line, after seeding
 * the same shared-folder {@code android-launcher.json} contract Volt Plus uses for Starling
 * ({@code open_directly} + the selected line). On first entry the Nos Turbo engine downloads that
 * line's game files from Mojang itself, then opens the game.
 */
final class NostalgiaBundled {
    private static final String TAG = "VoltNostalgia";

    /** Published by the Nostalgia Android releases (its app id since 1.0.3). */
    private static final String PACKAGE = "org.nostalgiamc.nosturbo";
    private static final String ASSET = "nostalgia-android-1.0.5.apk";
    private static final String BUNDLED_VERSION = "1.0.5";
    private static final long BUNDLED_SIZE = 42637930L;
    /** SHA-256 of the official {@code android-v1.0.5} release asset. */
    private static final String BUNDLED_SHA256 =
            "bd37c5d7eaa020813d029bc4c04726e074ac88940bc93a9d98b64e616c33eb76";
    /** The Minecraft line the dashboard option plays (the bundled app itself is 1.0.5). */
    private static final String GAME_LINE = "1.8.9";
    /**
     * Shared-storage folder names Nos Turbo may use for its game folder (Starling-style
     * shell). "Starling" is the shell's own default name; it is seeded only when no
     * Nos-Turbo-named folder exists, so a real Starling folder is left alone otherwise.
     */
    private static final String[] SHARED_FOLDERS = {
            "NosTurbo", "Nostalgia", "nos-turbo", "Nos Turbo", "nosturbo", "Horizon", "Starling"
    };
    private static final String INSTALL_ACTION = "vp.net.voltplus.NOSTALGIA_INSTALL";
    private static final long POLL_INTERVAL_MS = 3000L;
    private static final int POLL_ATTEMPTS = 100;

    /** Guards against repeated Play taps starting parallel install sessions. */
    private static final AtomicBoolean INSTALLING = new AtomicBoolean(false);

    private NostalgiaBundled() {
    }

    /**
     * Opens the {@value #GAME_LINE} game directly if a new-enough copy is installed, otherwise
     * installs the bundled APK and opens the game when Android reports success. Returns a short
     * code for the Rust dashboard: {@code launched}, {@code installing},
     * {@code needs_permission}, {@code missing_asset} or {@code unsupported_abi}. Safe to call
     * from any thread.
     */
    static String launch(final Activity activity) {
        PackageManager pm = activity.getPackageManager();
        String installed = versionName(pm, PACKAGE);
        if (installed != null && compareVersions(installed, BUNDLED_VERSION) >= 0) {
            dumpDiagnostics(pm);
            if (!canWriteSharedStorage(activity)) {
                // Direct play is decided by the game's own shared-folder config
                // (android-launcher.json `open_directly`); without all-files access that
                // config cannot be seeded and the game would only open its dashboard.
                openAllFilesSettings(activity);
                return "needs_permission";
            }
            if (openGameDirectly(activity)) {
                return "launched";
            }
        }
        boolean arm64 = false;
        for (String abi : Build.SUPPORTED_ABIS) {
            if ("arm64-v8a".equals(abi)) {
                arm64 = true;
                break;
            }
        }
        if (!arm64) {
            Log.w(TAG, "Nostalgia 1.0.5 is arm64-only; this device reports "
                    + java.util.Arrays.toString(Build.SUPPORTED_ABIS));
            return "unsupported_abi";
        }
        if (!assetPresent(activity)) {
            Log.e(TAG, "Bundled asset missing: " + ASSET);
            return "missing_asset";
        }
        if (Build.VERSION.SDK_INT >= 26 && !pm.canRequestPackageInstalls()) {
            openInstallSettings(activity);
            return "needs_permission";
        }
        if (!INSTALLING.compareAndSet(false, true)) {
            return "installing";
        }
        new Thread(new Runnable() {
            @Override
            public void run() {
                install(activity);
            }
        }, "volt-nostalgia-install").start();
        return "installing";
    }

    /** Extracts (once), verifies and installs the bundled APK; the receiver/poll then opens it. */
    private static void install(Activity activity) {
        InstallWatcher watcher = null;
        try {
            File apk = ensureExtracted(activity);
            if (apk == null) {
                toast(activity, "The bundled Nostalgia APK failed its integrity check and was "
                        + "not installed.");
                INSTALLING.set(false);
                return;
            }
            watcher = new InstallWatcher(activity);
            watcher.start();
            installWithSession(activity, apk, watcher.callback());
        } catch (Throwable error) {
            Log.e(TAG, "Installing the bundled Nostalgia APK failed", error);
            toast(activity, "Nostalgia could not be installed. Tap Play to try again.");
            if (watcher != null) {
                watcher.cancel();
            } else {
                INSTALLING.set(false);
            }
        }
    }

    private static void installWithSession(Activity activity, File apk, android.app.PendingIntent callback)
            throws Exception {
        PackageInstaller installer = activity.getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams params =
                new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        params.setAppPackageName(PACKAGE);
        int sessionId = installer.createSession(params);
        PackageInstaller.Session session = installer.openSession(sessionId);
        boolean committed = false;
        try {
            try (OutputStream out = session.openWrite(ASSET, 0, apk.length());
                    FileInputStream in = new FileInputStream(apk)) {
                byte[] buffer = new byte[256 * 1024];
                int read;
                while ((read = in.read(buffer)) >= 0) {
                    if (read > 0) {
                        out.write(buffer, 0, read);
                    }
                }
                session.fsync(out);
            }
            session.commit(callback.getIntentSender());
            committed = true;
        } finally {
            try {
                if (!committed) {
                    session.abandon();
                }
            } catch (Throwable ignored) {
                // The session may already be gone.
            }
            session.close();
        }
    }

    /** Copies the bundled asset into the cache once; every use re-verifies size and SHA-256. */
    private static File ensureExtracted(Activity activity) throws Exception {
        File dir = new File(activity.getCacheDir(), "nostalgia");
        if (!dir.isDirectory()) {
            dir.mkdirs();
        }
        File dest = new File(dir, ASSET);
        if (dest.isFile()
                && dest.length() == BUNDLED_SIZE
                && BUNDLED_SHA256.equals(sha256(dest))) {
            return dest;
        }
        File part = new File(dir, ASSET + ".part");
        try (InputStream in = activity.getAssets().open(ASSET);
                OutputStream out = new FileOutputStream(part)) {
            byte[] buffer = new byte[256 * 1024];
            int read;
            while ((read = in.read(buffer)) >= 0) {
                if (read > 0) {
                    out.write(buffer, 0, read);
                }
            }
        }
        long partSize = part.length();
        boolean intact = partSize == BUNDLED_SIZE && BUNDLED_SHA256.equals(sha256(part));
        if (!intact) {
            Log.e(TAG, "Bundled Nostalgia APK failed verification (size " + partSize + ")");
            part.delete();
            dest.delete();
            return null;
        }
        if (dest.exists()) {
            dest.delete();
        }
        if (!part.renameTo(dest)) {
            try (InputStream in = new FileInputStream(part);
                    OutputStream out = new FileOutputStream(dest)) {
                byte[] buffer = new byte[256 * 1024];
                int read;
                while ((read = in.read(buffer)) >= 0) {
                    if (read > 0) {
                        out.write(buffer, 0, read);
                    }
                }
            }
            part.delete();
        }
        return dest;
    }

    private static String sha256(File file) {
        try (InputStream in = new FileInputStream(file)) {
            MessageDigest digest = MessageDigest.getInstance("SHA-256");
            byte[] buffer = new byte[256 * 1024];
            int read;
            while ((read = in.read(buffer)) >= 0) {
                if (read > 0) {
                    digest.update(buffer, 0, read);
                }
            }
            StringBuilder hex = new StringBuilder(64);
            for (byte b : digest.digest()) {
                hex.append(String.format("%02x", b & 0xff));
            }
            return hex.toString();
        } catch (Throwable error) {
            Log.w(TAG, "SHA-256 of " + file.getName() + " failed", error);
            return null;
        }
    }

    /**
     * Watches one install session to completion: the PackageInstaller callback broadcast is the
     * primary signal, and a short poll for the installed package is the backup in case the
     * broadcast is not delivered to a dynamically registered receiver on some OEM build.
     */
    private static final class InstallWatcher {
        private final Activity activity;
        private final Handler handler = new Handler(Looper.getMainLooper());
        private final BroadcastReceiver receiver;
        private final Runnable poll = new Runnable() {
            private int attempts;

            @Override
            public void run() {
                if (done) {
                    return;
                }
                String installed = versionName(activity.getPackageManager(), PACKAGE);
                if (installed != null && compareVersions(installed, BUNDLED_VERSION) >= 0) {
                    succeed();
                    return;
                }
                if (++attempts < POLL_ATTEMPTS) {
                    handler.postDelayed(this, POLL_INTERVAL_MS);
                }
            }
        };
        private boolean done;

        InstallWatcher(final Activity activity) {
            this.activity = activity;
            this.receiver = new BroadcastReceiver() {
                @Override
                public void onReceive(Context context, Intent intent) {
                    if (done || intent == null) {
                        return;
                    }
                    int status = intent.getIntExtra(
                            PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
                    if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
                        Intent confirm;
                        if (Build.VERSION.SDK_INT >= 33) {
                            confirm = intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent.class);
                        } else {
                            confirm = intent.getParcelableExtra(Intent.EXTRA_INTENT);
                        }
                        if (confirm != null) {
                            confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                            try {
                                activity.startActivity(confirm);
                            } catch (Throwable error) {
                                Log.w(TAG, "Could not show the installer confirmation", error);
                            }
                        }
                    } else if (status == PackageInstaller.STATUS_SUCCESS) {
                        succeed();
                    } else {
                        Log.e(TAG, "Bundled Nostalgia install ended with Android status " + status);
                        toast(activity, "Nostalgia install was not completed. Tap Play to try again.");
                        finish();
                    }
                }
            };
        }

        android.app.PendingIntent callback() {
            Intent intent = new Intent(INSTALL_ACTION);
            intent.setPackage(activity.getPackageName());
            return android.app.PendingIntent.getBroadcast(activity, 0, intent,
                    android.app.PendingIntent.FLAG_UPDATE_CURRENT
                            | android.app.PendingIntent.FLAG_MUTABLE);
        }

        void start() {
            IntentFilter filter = new IntentFilter(INSTALL_ACTION);
            if (Build.VERSION.SDK_INT >= 33) {
                activity.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED);
            } else {
                activity.registerReceiver(receiver, filter);
            }
            handler.postDelayed(poll, POLL_INTERVAL_MS);
        }

        void succeed() {
            finish();
            openGameDirectly(activity);
        }

        void cancel() {
            finish();
        }

        private void finish() {
            if (done) {
                return;
            }
            done = true;
            INSTALLING.set(false);
            handler.removeCallbacks(poll);
            try {
                activity.unregisterReceiver(receiver);
            } catch (Throwable ignored) {
                // Already unregistered.
            }
        }
    }

    /**
     * Opens the {@value #GAME_LINE} game straight away — never the Nostalgia launcher entry —
     * and steps Volt Plus back. Game components are resolved from the package manager (see
     * {@link #gameComponents}); the launcher component is only the last fallback for a
     * single-activity install, where the same direct-play extras and the seeded shared-folder
     * config ask it to skip its dashboard. Returns false when nothing launchable is installed.
     */
    private static boolean openGameDirectly(final Activity activity) {
        final List<ComponentName> components = gameComponents(activity.getPackageManager());
        if (components.isEmpty()) {
            Log.w(TAG, "No launchable activity found in " + PACKAGE);
            return false;
        }
        seedSharedConfig(activity);
        Runnable open = new Runnable() {
            @Override
            public void run() {
                if (activity.isFinishing() || activity.isDestroyed()) {
                    return;
                }
                try {
                    WallpaperPlayer.get().stop();
                    MusicPlayer.get().onAppPause();
                } catch (Throwable ignored) {
                    // Media best-effort: the launch matters more.
                }
                for (ComponentName component : components) {
                    try {
                        Log.i(TAG, "Opening Nos Turbo game directly: "
                                + component.flattenToShortString() + " (" + GAME_LINE + ")");
                        activity.startActivity(directIntent(component));
                        activity.moveTaskToBack(true);
                        return;
                    } catch (Throwable error) {
                        Log.w(TAG, "Could not start " + component.flattenToShortString()
                                + ", trying the next candidate", error);
                    }
                }
                Log.e(TAG, "No Nos Turbo activity could be started for " + GAME_LINE);
                toast(activity, "The bundled 1.8.9 game is installed but could not be opened. "
                        + "Tap Play again.");
            }
        };
        if (Looper.myLooper() == Looper.getMainLooper()) {
            open.run();
        } else {
            activity.runOnUiThread(open);
        }
        return true;
    }

    /**
     * The installed package's game activities in launch order: every non-launcher activity
     * first (a NativeActivity/GameActivity host — by {@code android.app.lib_name} meta-data or a
     * Game/Native/Turbo name — outranks the rest), then the launcher activity as the fallback
     * for single-activity installs. On Android 12+ only exported activities can be started
     * from another app, so non-exported ones are skipped there.
     */
    private static List<ComponentName> gameComponents(PackageManager pm) {
        Set<String> launcher = new HashSet<>();
        try {
            Intent entry = new Intent(Intent.ACTION_MAIN)
                    .addCategory(Intent.CATEGORY_LAUNCHER)
                    .setPackage(PACKAGE);
            for (ResolveInfo info : pm.queryIntentActivities(entry, 0)) {
                if (info.activityInfo != null) {
                    launcher.add(info.activityInfo.name);
                    if (info.activityInfo.targetActivity != null) {
                        launcher.add(info.activityInfo.targetActivity);
                    }
                }
            }
        } catch (Throwable ignored) {
            // Fall through: the activity list below still yields candidates.
        }
        List<ActivityInfo> games = new ArrayList<>();
        try {
            PackageInfo pkg = pm.getPackageInfo(PACKAGE,
                    PackageManager.GET_ACTIVITIES | PackageManager.GET_META_DATA);
            if (pkg != null && pkg.activities != null) {
                for (ActivityInfo info : pkg.activities) {
                    if (info == null || launcher.contains(info.name)) {
                        continue;
                    }
                    if (Build.VERSION.SDK_INT >= 31 && !info.exported) {
                        continue;
                    }
                    games.add(info);
                }
            }
        } catch (Throwable error) {
            Log.w(TAG, "Could not list activities of " + PACKAGE, error);
        }
        Collections.sort(games, new Comparator<ActivityInfo>() {
            @Override
            public int compare(ActivityInfo a, ActivityInfo b) {
                return Integer.compare(gameScore(b), gameScore(a));
            }
        });
        List<ComponentName> components = new ArrayList<>();
        for (ActivityInfo info : games) {
            components.add(new ComponentName(PACKAGE, info.name));
        }
        for (String name : launcher) {
            ComponentName component = new ComponentName(PACKAGE, name);
            if (!components.contains(component)) {
                components.add(component);
            }
        }
        return components;
    }

    /** How likely an activity is the native game host rather than a helper screen. */
    private static int gameScore(ActivityInfo info) {
        int score = 0;
        if (info.metaData != null && info.metaData.containsKey("android.app.lib_name")) {
            score += 50;
        }
        String simple = info.name;
        int dot = simple.lastIndexOf('.');
        if (dot >= 0) {
            simple = simple.substring(dot + 1);
        }
        String lower = simple.toLowerCase();
        if (lower.contains("game")) {
            score += 40;
        }
        if (lower.contains("native")) {
            score += 30;
        }
        if (lower.contains("turbo")) {
            score += 20;
        }
        if (lower.contains("nos")) {
            score += 10;
        }
        return score;
    }

    /**
     * The direct-play intent for one component: explicit, selecting the {@value #GAME_LINE}
     * line under every key such configs/selection flows use, and asking to skip the launcher
     * dashboard. Unknown extras are ignored by an activity that does not read them.
     */
    private static Intent directIntent(ComponentName component) {
        Intent intent = new Intent();
        intent.setComponent(component);
        intent.setData(Uri.parse("nosturbo://play?version=" + GAME_LINE));
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                | Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED);
        for (String key : new String[]{
                "version", "minecraft_version", "game_version", "mc_version",
                "selected_version", "version_line", "line"}) {
            intent.putExtra(key, GAME_LINE);
        }
        for (String key : new String[]{
                "direct_play", "open_directly", "skip_launcher", "auto_play", "play"}) {
            intent.putExtra(key, true);
        }
        return intent;
    }

    /**
     * Best-effort seeding of the shared game folder's {@code android-launcher.json} — the same
     * contract Volt Plus writes for Starling — so a Nos Turbo start in that folder opens
     * straight into the game on the {@value #GAME_LINE} line instead of its dashboard. Only
     * folders that already exist are seeded, plus the default {@code NosTurbo} folder when
     * none exists yet; existing keys are preserved. Skipped without all-files access.
     */
    private static void seedSharedConfig(Activity activity) {
        if (!canWriteSharedStorage(activity)) {
            Log.i(TAG, "Shared-folder seeding skipped (no all-files access)");
            return;
        }
        try {
            File root = Environment.getExternalStorageDirectory();
            List<File> folders = new ArrayList<>();
            for (String name : SHARED_FOLDERS) {
                if ("Starling".equals(name)) {
                    continue; // Seeded below only when nothing Nos-Turbo-named exists.
                }
                File folder = new File(root, name);
                if (folder.isDirectory()) {
                    folders.add(folder);
                }
            }
            if (folders.isEmpty()) {
                File starling = new File(root, "Starling");
                if (starling.isDirectory()) {
                    folders.add(starling);
                } else {
                    // The game creates its folder on first start; pre-seed the two names
                    // the Starling-style shell may use so that first start opens directly.
                    for (String name : new String[]{"NosTurbo", "Starling"}) {
                        File folder = new File(root, name);
                        if (folder.mkdirs()) {
                            folders.add(folder);
                        }
                    }
                }
            }
            for (File folder : folders) {
                seedFolder(folder);
            }
            File extFiles = new File(root, "Android/data/" + PACKAGE + "/files");
            if (extFiles.isDirectory()) {
                seedFolder(extFiles);
            }
        } catch (Throwable error) {
            Log.w(TAG, "Could not seed the shared Nos Turbo config", error);
        }
    }

    private static void seedFolder(File folder) throws Exception {
        File config = new File(folder, "android-launcher.json");
        JSONObject json;
        if (config.isFile()) {
            String text = new String(Files.readAllBytes(config.toPath()), StandardCharsets.UTF_8);
            json = new JSONObject(text);
        } else {
            json = new JSONObject();
        }
        json.put("open_directly", true);
        json.put("onboarding", "complete");
        if (!json.has("profile")) {
            json.put("profile", 0);
        }
        for (String key : new String[]{
                "version", "game_version", "minecraft_version", "selected_version", "line"}) {
            json.put(key, GAME_LINE);
        }
        File part = new File(folder, "android-launcher.json.part");
        Files.write(part.toPath(), json.toString(2).getBytes(StandardCharsets.UTF_8));
        try {
            Files.move(part.toPath(), config.toPath(),
                    StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
        } catch (Throwable ignored) {
            Files.move(part.toPath(), config.toPath(), StandardCopyOption.REPLACE_EXISTING);
        }
        // Some builds also accept the Play marker beside the config; a stale
        // launcher-open would force the dashboard, so clear it where present.
        try {
            Files.write(new File(folder, "launcher-play").toPath(), new byte[0]);
        } catch (Throwable ignored) {
            // Best-effort: the config above is the deciding input.
        }
        try {
            Files.deleteIfExists(new File(folder, "launcher-open").toPath());
        } catch (Throwable ignored) {
            // Nothing to clear.
        }
        Log.i(TAG, "Seeded direct-play config in " + folder.getName());
    }

    private static boolean canWriteSharedStorage(Activity activity) {
        if (Build.VERSION.SDK_INT >= 30) {
            return Environment.isExternalStorageManager();
        }
        return activity.checkSelfPermission(android.Manifest.permission.WRITE_EXTERNAL_STORAGE)
                == PackageManager.PERMISSION_GRANTED;
    }

    /**
     * Opens Volt Plus's all-files-access screen: seeding the shared-folder config that makes
     * Nos Turbo open straight into the game needs it on Android 11+. The caller returns
     * {@code needs_permission}; once granted, the next Play tap seeds and launches directly.
     */
    private static void openAllFilesSettings(final Activity activity) {
        toast(activity, "Allow all-files access for Volt Plus so 1.8.9 can open straight "
                + "into the game, then tap Play again.");
        Runnable open = new Runnable() {
            @Override
            public void run() {
                if (activity.isFinishing() || activity.isDestroyed()) {
                    return;
                }
                Intent intent;
                if (Build.VERSION.SDK_INT >= 30) {
                    intent = new Intent(
                            Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                            Uri.parse("package:" + activity.getPackageName()));
                } else {
                    intent = new Intent(
                            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.parse("package:" + activity.getPackageName()));
                }
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                try {
                    activity.startActivity(intent);
                } catch (Throwable error) {
                    Log.w(TAG, "Could not open the all-files-access settings", error);
                }
            }
        };
        if (Looper.myLooper() == Looper.getMainLooper()) {
            open.run();
        } else {
            activity.runOnUiThread(open);
        }
    }

    /**
     * Logs the installed Nos Turbo package's activities (name, exported, process, launch
     * mode, native-lib meta-data, heuristic score) and the launcher resolution, alias targets
     * included, so a mis-launch can be diagnosed from logcat ({@value #TAG}) instead of
     * guessing the other app's internals.
     */
    private static void dumpDiagnostics(PackageManager pm) {
        try {
            PackageInfo pkg = pm.getPackageInfo(PACKAGE,
                    PackageManager.GET_ACTIVITIES | PackageManager.GET_META_DATA);
            if (pkg != null && pkg.activities != null) {
                for (ActivityInfo info : pkg.activities) {
                    if (info == null) {
                        continue;
                    }
                    String lib = "-";
                    if (info.metaData != null) {
                        Object value = info.metaData.get("android.app.lib_name");
                        if (value != null) {
                            lib = String.valueOf(value);
                        }
                    }
                    Log.i(TAG, "activity " + info.name
                            + " exported=" + info.exported
                            + " process=" + info.processName
                            + " launchMode=" + info.launchMode
                            + " lib=" + lib
                            + " score=" + gameScore(info));
                }
            }
            Intent entry = new Intent(Intent.ACTION_MAIN)
                    .addCategory(Intent.CATEGORY_LAUNCHER).setPackage(PACKAGE);
            for (ResolveInfo resolved : pm.queryIntentActivities(entry, 0)) {
                if (resolved.activityInfo != null) {
                    Log.i(TAG, "launcher-entry name=" + resolved.activityInfo.name
                            + " target=" + resolved.activityInfo.targetActivity);
                }
            }
        } catch (Throwable error) {
            Log.w(TAG, "Could not dump Nos Turbo diagnostics", error);
        }
    }

    private static void openInstallSettings(final Activity activity) {
        toast(activity, "Allow Volt Plus to install the bundled 1.8.9 game, then tap Play again.");
        Runnable open = new Runnable() {
            @Override
            public void run() {
                if (activity.isFinishing() || activity.isDestroyed()) {
                    return;
                }
                Intent intent = new Intent(
                        Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.parse("package:" + activity.getPackageName()));
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                try {
                    activity.startActivity(intent);
                } catch (Throwable error) {
                    Log.w(TAG, "Could not open the install-permission settings", error);
                }
            }
        };
        if (Looper.myLooper() == Looper.getMainLooper()) {
            open.run();
        } else {
            activity.runOnUiThread(open);
        }
    }

    private static boolean assetPresent(Activity activity) {
        try (InputStream in = activity.getAssets().open(ASSET)) {
            return in != null;
        } catch (Throwable error) {
            return false;
        }
    }

    private static String versionName(PackageManager pm, String pkg) {
        try {
            PackageInfo info = pm.getPackageInfo(pkg, 0);
            return info != null ? info.versionName : null;
        } catch (Throwable error) {
            return null;
        }
    }

    /** Compares dotted versions numerically ({@code 1.0.10} &gt; {@code 1.0.5}); suffixes are cut. */
    private static int compareVersions(String left, String right) {
        String[] a = left.split("\\.");
        String[] b = right.split("\\.");
        int count = Math.max(a.length, b.length);
        for (int i = 0; i < count; i++) {
            int av = i < a.length ? numericPrefix(a[i]) : 0;
            int bv = i < b.length ? numericPrefix(b[i]) : 0;
            if (av != bv) {
                return av < bv ? -1 : 1;
            }
        }
        return 0;
    }

    private static int numericPrefix(String part) {
        int value = 0;
        boolean seenDigit = false;
        for (int i = 0; i < part.length(); i++) {
            char c = part.charAt(i);
            if (c < '0' || c > '9') {
                break;
            }
            seenDigit = true;
            value = value * 10 + (c - '0');
        }
        return seenDigit ? value : 0;
    }

    private static void toast(final Activity activity, final String message) {
        Runnable show = new Runnable() {
            @Override
            public void run() {
                try {
                    Toast.makeText(activity.getApplicationContext(), message, Toast.LENGTH_LONG)
                            .show();
                } catch (Throwable ignored) {
                    // A toast must never take the launcher down.
                }
            }
        };
        if (Looper.myLooper() == Looper.getMainLooper()) {
            show.run();
        } else {
            activity.runOnUiThread(show);
        }
    }
}
