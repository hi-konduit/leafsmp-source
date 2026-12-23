package net.leafsmp.geyser.offhand;

import java.io.IOException;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

import org.geysermc.event.subscribe.Subscribe;
import org.geysermc.geyser.api.command.Command;
import org.geysermc.geyser.api.connection.GeyserConnection;
import org.geysermc.geyser.api.event.bedrock.ClientEmoteEvent;
import org.geysermc.geyser.api.event.bedrock.SessionJoinEvent;
import org.geysermc.geyser.api.event.lifecycle.GeyserDefineCommandsEvent;
import org.geysermc.geyser.api.event.lifecycle.GeyserPostInitializeEvent;
import org.geysermc.geyser.api.event.lifecycle.GeyserRegisterPermissionsEvent;
import org.geysermc.geyser.api.extension.Extension;
import org.geysermc.geyser.api.util.TriState;

/**
 * Offhand swap for Bedrock players on Leaf SMP, v2.
 *
 * <p>Three triggers. All send the real Java {@code SWAP_ITEM_WITH_OFFHAND} player action
 * through {@link GeyserConnection#requestOffhandSwap()}:
 * <ul>
 *   <li>Any Bedrock emote. The emote is cancelled, so other Bedrock players never see it.</li>
 *   <li>{@code /offhand swap} (alias {@code /offhand s}).</li>
 *   <li>NEW in v2: a double sneak (two sneak presses within 400 ms, 500 ms cooldown).
 *       Toggle per player with {@code /offhand doublesneak on|off}.</li>
 * </ul>
 *
 * <p>Geyser 2.12.2 has no sneak event in its extension API, so double sneak samples
 * the internal session's sneak flag (see {@link GeyserSneakSource}). If those internals are
 * not visible, double sneak is switched off, an ERROR is logged, and the other two triggers
 * keep working.
 *
 * <p>Never install this together with EmoteOffhand: two swaps per emote cancel out.
 */
public class LeafOffhand implements Extension {
    static final String VERSION = "2.0.0";
    static final String EMOTE_OFFHAND_ID = "emoteoffhand";
    static final String PERMISSION = "leafoffhand.command.swap";
    static final String SNEAK_PERMISSION = "leafoffhand.command.doublesneak";
    static final String PROP_DEFAULT = "leafoffhand.doublesneak.default";
    static final String PROP_AIR_GUARD = "leafoffhand.doublesneak.airguard";

    /** False while the official EmoteOffhand extension is also loaded. */
    volatile boolean emoteSwap = true;
    /** False when Geyser's internal session class is not reachable. */
    volatile boolean sneakSupported;

    private volatile DoubleSneakSettings settings = new DoubleSneakSettings(true, null);
    private volatile boolean airGuard;
    private final Map<GeyserConnection, SneakWatcher> watchers = new ConcurrentHashMap<>();

    @Override
    public String rootCommand() {
        return "offhand";
    }

    @Subscribe
    public void onPostInitialize(GeyserPostInitializeEvent ignored) {
        boolean defaultOn = !"off".equalsIgnoreCase(System.getProperty(PROP_DEFAULT, "on"));
        this.airGuard = Boolean.getBoolean(PROP_AIR_GUARD);
        this.settings = new DoubleSneakSettings(defaultOn, this.dataFolder().resolve("doublesneak.properties"));
        try {
            this.settings.load();
        } catch (IOException e) {
            this.logger().error("Could not read doublesneak.properties: " + e);
        }
        try {
            Class.forName("org.geysermc.geyser.session.GeyserSession");
            Class.forName(GeyserSneakSource.class.getName());
            this.sneakSupported = true;
        } catch (ClassNotFoundException | LinkageError e) {
            this.sneakSupported = false;
            this.logger().error("Geyser internals not visible (" + e + "): double sneak is OFF."
                + " Emote key and /offhand swap still work.");
        }
        if (this.extensionManager().extension(EMOTE_OFFHAND_ID) != null) {
            this.emoteSwap = false;
            this.logger().error("EmoteOffhand is also installed: two swaps per emote cancel out."
                + " LeafOffhand's emote swap is OFF. Remove EmoteOffhand.jar to use LeafOffhand.");
        } else {
            this.logger().info("LeafOffhand " + VERSION + " loaded: emote = offhand swap (emote hidden), /offhand swap,"
                + " double sneak " + (this.sneakSupported ? (defaultOn ? "ON by default" : "OFF by default") : "UNAVAILABLE")
                + " (400 ms window, 500 ms cooldown, air guard " + (this.airGuard ? "on" : "off") + ")");
        }
    }

    /** Runs even when Geyser pre-cancels the event (emotes-enabled: false). */
    @Subscribe(ignoreCancelled = true)
    public void onEmote(ClientEmoteEvent event) {
        if (!this.emoteSwap) {
            return;
        }
        event.connection().requestOffhandSwap();
        // Hide the emote from other Bedrock players: the key is a combat bind now.
        event.setCancelled(true);
    }

    @Subscribe
    public void onSessionJoin(SessionJoinEvent event) {
        GeyserConnection connection = event.connection();
        if (this.sneakSupported && this.settings.enabled(key(connection))) {
            this.startWatcher(connection);
        }
    }

    private static String key(GeyserConnection connection) {
        String xuid = connection.xuid();
        return xuid != null && !xuid.isEmpty() ? xuid : connection.bedrockUsername();
    }

    private void startWatcher(GeyserConnection connection) {
        SneakWatcher watcher = this.watchers.computeIfAbsent(connection, c -> {
            GeyserSneakSource source = GeyserSneakSource.of(c);
            if (source == null) {
                return null;
            }
            String key = key(c);
            return new SneakWatcher(source, () -> System.nanoTime() / 1_000_000L,
                () -> this.settings.enabled(key), this.airGuard,
                e -> this.logger().error("Double sneak stopped for " + c.bedrockUsername() + ": " + e));
        });
        if (watcher != null) {
            watcher.start();
        }
    }

    /** Everyone may swap: grant the permissions by default on every platform. */
    @Subscribe
    public void onRegisterPermissions(GeyserRegisterPermissionsEvent event) {
        event.register(PERMISSION, TriState.TRUE);
        event.register(SNEAK_PERMISSION, TriState.TRUE);
    }

    @Subscribe
    public void onDefineCommands(GeyserDefineCommandsEvent event) {
        // source(GeyserConnection.class): Geyser refuses to build a command without a
        // source type, and this one makes only Bedrock sessions able to run it.
        event.register(Command.<GeyserConnection>builder(this)
            .source(GeyserConnection.class)
            .name("swap")
            .aliases(List.of("s"))
            .description("Swap your main-hand and offhand items (Bedrock players).")
            .permission(PERMISSION)
            .playerOnly(true)
            .bedrockOnly(true)
            .executor((connection, command, args) -> connection.requestOffhandSwap())
            .build());
        event.register(Command.<GeyserConnection>builder(this)
            .source(GeyserConnection.class)
            .name("doublesneak")
            .aliases(List.of("ds"))
            .description("Double-sneak swaps your hands: /offhand doublesneak on|off (Bedrock players).")
            .permission(SNEAK_PERMISSION)
            .playerOnly(true)
            .bedrockOnly(true)
            .executor((connection, command, args) -> this.runDoubleSneak(connection, args))
            .build());
    }

    void runDoubleSneak(GeyserConnection connection, String[] args) {
        if (!this.sneakSupported) {
            connection.sendMessage("Double sneak is unavailable on this server. Use the emote key or /offhand swap.");
            return;
        }
        String key = key(connection);
        Boolean wanted = DoubleSneakSettings.parseToggle(args);
        if (wanted == null) {
            connection.sendMessage("Double sneak swap is " + (this.settings.enabled(key) ? "ON" : "OFF")
                + ". Use /offhand doublesneak on|off.");
            return;
        }
        try {
            this.settings.set(key, wanted);
        } catch (IOException e) {
            this.logger().error("Could not save doublesneak.properties: " + e);
        }
        if (wanted) {
            this.startWatcher(connection);
        }
        connection.sendMessage("Double sneak swap is now " + (wanted ? "ON" : "OFF") + ".");
    }
}
