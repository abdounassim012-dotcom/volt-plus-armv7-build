package dev.horizon.android;

import android.content.Context;
import java.io.File;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import org.json.JSONObject;

/** One-shot, hash-pinned request shared with the Rust native-activity wrapper. */
final class NostalgiaLaunch {
    static final String REQUEST_FILE = "nostalgia-native-launch.json";
    private static final String LIBRARY_SHA256 =
            "1195edd290511404f29903e488433bc8b8e3b1b6667bc2488bd912fe6682235f";

    private NostalgiaLaunch() {}

    static boolean requested(Context context) {
        if (context == null) return false;
        File request = new File(context.getFilesDir(), REQUEST_FILE);
        try {
            return request.isFile() && !Files.isSymbolicLink(request.toPath());
        } catch (Throwable ignored) {
            return false;
        }
    }

    /** Return the supplied library only after checking its identity and hash. */
    static File library(Context context) {
        if (!requested(context)) return null;
        try {
            File files = context.getFilesDir().getCanonicalFile();
            File isolated = new File(files, "nostalgia-1.8.9");
            File runtime = new File(isolated, "runtime");
            File library = new File(runtime, "libhorizon_android.so");
            for (File path : new File[] {isolated, runtime, library}) {
                if (Files.isSymbolicLink(path.toPath())) return null;
            }
            if (!isolated.isDirectory() || !runtime.isDirectory() || !library.isFile()) return null;
            File canonicalFiles = files;
            File canonicalIsolated = isolated.getCanonicalFile();
            File canonicalLibrary = library.getCanonicalFile();
            if (!canonicalIsolated.getPath().startsWith(canonicalFiles.getPath() + File.separator)
                    || !canonicalLibrary.getPath().startsWith(
                            canonicalIsolated.getPath() + File.separator)) {
                return null;
            }
            File request = new File(files, REQUEST_FILE);
            JSONObject json = new JSONObject(
                    new String(Files.readAllBytes(request.toPath()), StandardCharsets.UTF_8));
            if (!"1.8.9".equals(json.optString("edition"))
                    || !LIBRARY_SHA256.equals(json.optString("library_sha256"))
                    || !canonicalFiles.equals(new File(json.optString("app_home")).getCanonicalFile())
                    || !canonicalIsolated.equals(new File(json.optString("game_home")).getCanonicalFile())
                    || !canonicalLibrary.equals(new File(json.optString("library")).getCanonicalFile())) {
                return null;
            }
            MessageDigest digest = MessageDigest.getInstance("SHA-256");
            try (InputStream input = Files.newInputStream(library.toPath())) {
                byte[] buffer = new byte[1024 * 1024];
                int read;
                while ((read = input.read(buffer)) != -1) {
                    digest.update(buffer, 0, read);
                }
            }
            StringBuilder hex = new StringBuilder(64);
            for (byte value : digest.digest()) {
                hex.append(String.format("%02x", value & 0xff));
            }
            return LIBRARY_SHA256.equals(hex.toString()) ? library : null;
        } catch (Throwable ignored) {
            return null;
        }
    }

    static void clear(Context context) {
        if (context == null) return;
        new File(context.getFilesDir(), REQUEST_FILE).delete();
        try {
            android.system.Os.unsetenv("HORIZON_HOME");
            android.system.Os.unsetenv("NOS_EDITION");
            android.system.Os.unsetenv("HORIZON_GAME_LIBRARY");
        } catch (Throwable ignored) {}
    }
}
