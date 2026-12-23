package net.leafsmp.geyser.shield;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Locale;
import java.util.Properties;

/** Settings for LeafShield. Read from {@code config.properties} in the extension folder. */
public final class ShieldConfig {
    /** Which entity clicks may raise the shield. */
    public enum EntityMode { PLAYERS, ALL, OFF }

    public boolean enabled = true;
    /**
     * How long the shield stays up after the last use signal when the client sends
     * no release. Each new use signal renews it. See BEDROCK-SHIELD-REPORT.md section 6.
     */
    public long holdTimeoutMs = 400;
    public boolean offhandConsumables = true;
    public boolean blockClick = true;
    public EntityMode entityMode = EntityMode.PLAYERS;
    public boolean debug = false;
    /** Extra main-hand item ids that count as "no right-click action" (comma list in the file). */
    public java.util.Set<String> extraPassive = new java.util.HashSet<>();

    public static ShieldConfig load(Path file) throws IOException {
        Properties p = new Properties();
        if (Files.exists(file)) {
            try (InputStream in = Files.newInputStream(file)) {
                p.load(in);
            }
        }
        ShieldConfig c = new ShieldConfig();
        c.enabled = Boolean.parseBoolean(p.getProperty("enabled", "true"));
        c.holdTimeoutMs = clamp(parseLong(p.getProperty("hold-timeout-ms"), 400), 100, 5000);
        c.offhandConsumables = Boolean.parseBoolean(p.getProperty("offhand-consumables", "true"));
        c.blockClick = Boolean.parseBoolean(p.getProperty("block-click", "true"));
        c.debug = Boolean.parseBoolean(p.getProperty("debug", "false"));
        try {
            c.entityMode = EntityMode.valueOf(p.getProperty("entity-click", "players").trim().toUpperCase(Locale.ROOT));
        } catch (IllegalArgumentException e) {
            c.entityMode = EntityMode.PLAYERS;
        }
        for (String s : p.getProperty("extra-passive-items", "").split(",")) {
            if (!s.isBlank()) {
                c.extraPassive.add(s.trim());
            }
        }
        return c;
    }

    public void writeDefaultsIfMissing(Path file) throws IOException {
        if (Files.exists(file)) {
            return;
        }
        Files.createDirectories(file.getParent());
        String text = """
            # LeafShield: raise the offhand shield with the interact button, no crouch needed.
            enabled=true
            # Without a release signal from the Bedrock client, the shield drops this many ms after the last use signal.
            # Each new use signal renews it. Tune with /leafshield debug on during the playtest.
            hold-timeout-ms=400
            # Main hand has no right-click action and the offhand holds food or a potion: use the offhand item.
            offhand-consumables=true
            # Interact on a block that does nothing (stone, grass) may also raise the shield.
            block-click=true
            # players | all | off : which entity targets may raise the shield.
            entity-click=players
            debug=false
            # Extra main-hand item ids that have no right-click action, comma separated.
            extra-passive-items=
            """;
        try (OutputStream out = Files.newOutputStream(file)) {
            out.write(text.getBytes(java.nio.charset.StandardCharsets.UTF_8));
        }
    }

    private static long parseLong(String s, long dflt) {
        try {
            return s == null ? dflt : Long.parseLong(s.trim());
        } catch (NumberFormatException e) {
            return dflt;
        }
    }

    private static long clamp(long v, long lo, long hi) {
        return Math.max(lo, Math.min(hi, v));
    }
}
