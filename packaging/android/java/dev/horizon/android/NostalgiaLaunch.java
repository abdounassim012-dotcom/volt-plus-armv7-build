package dev.horizon.android;

import android.content.Context;
import java.io.File;
import java.nio.file.Files;

/** One-shot request shared with the Rust native-activity wrapper. */
final class NostalgiaLaunch {
    static final String REQUEST_FILE = "nostalgia-native-launch.json";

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

    static void clear(Context context) {
        if (context == null) return;
        new File(context.getFilesDir(), REQUEST_FILE).delete();
        try {
            android.system.Os.unsetenv("HORIZON_HOME");
        } catch (Throwable ignored) {}
    }
}
