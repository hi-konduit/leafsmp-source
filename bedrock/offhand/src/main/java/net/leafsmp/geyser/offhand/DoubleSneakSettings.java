package net.leafsmp.geyser.offhand;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Map;
import java.util.Properties;
import java.util.concurrent.ConcurrentHashMap;

/** Per-player double-sneak on/off, kept by Xbox id and saved as a properties file. */
final class DoubleSneakSettings {
    private final boolean defaultOn;
    private final Path file;
    private final Map<String, Boolean> overrides = new ConcurrentHashMap<>();

    DoubleSneakSettings(boolean defaultOn, Path file) {
        this.defaultOn = defaultOn;
        this.file = file;
    }

    boolean defaultOn() {
        return defaultOn;
    }

    boolean enabled(String key) {
        return overrides.getOrDefault(key, defaultOn);
    }

    synchronized void set(String key, boolean on) throws IOException {
        overrides.put(key, on);
        save();
    }

    synchronized void load() throws IOException {
        if (file == null || !Files.isRegularFile(file)) {
            return;
        }
        Properties p = new Properties();
        try (InputStream in = Files.newInputStream(file)) {
            p.load(in);
        }
        p.forEach((k, v) -> overrides.put((String) k, Boolean.parseBoolean((String) v)));
    }

    private void save() throws IOException {
        if (file == null) {
            return;
        }
        Files.createDirectories(file.getParent());
        Properties p = new Properties();
        overrides.forEach((k, v) -> p.setProperty(k, v.toString()));
        try (OutputStream out = Files.newOutputStream(file)) {
            p.store(out, "LeafOffhand double-sneak overrides (xuid=true|false)");
        }
    }

    /** "on" or "off" (also true/false/1/0), else null. */
    static Boolean parseToggle(String[] args) {
        if (args == null || args.length == 0) {
            return null;
        }
        return switch (args[0].toLowerCase(java.util.Locale.ROOT)) {
            case "on", "true", "1", "enable" -> Boolean.TRUE;
            case "off", "false", "0", "disable" -> Boolean.FALSE;
            default -> null;
        };
    }
}
