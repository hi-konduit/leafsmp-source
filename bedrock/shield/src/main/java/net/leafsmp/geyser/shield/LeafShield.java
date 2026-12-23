package net.leafsmp.geyser.shield;

import java.io.IOException;
import java.nio.file.Path;
import java.util.List;
import java.util.concurrent.ConcurrentHashMap;
import java.util.Map;

import org.cloudburstmc.protocol.bedrock.BedrockServerSession;
import org.cloudburstmc.protocol.bedrock.packet.BedrockPacketHandler;
import org.geysermc.event.subscribe.Subscribe;
import org.geysermc.geyser.api.command.Command;
import org.geysermc.geyser.api.connection.GeyserConnection;
import org.geysermc.geyser.api.event.bedrock.SessionDisconnectEvent;
import org.geysermc.geyser.api.event.bedrock.SessionJoinEvent;
import org.geysermc.geyser.api.event.lifecycle.GeyserDefineCommandsEvent;
import org.geysermc.geyser.api.event.lifecycle.GeyserPostInitializeEvent;
import org.geysermc.geyser.api.event.lifecycle.GeyserRegisterPermissionsEvent;
import org.geysermc.geyser.api.extension.Extension;
import org.geysermc.geyser.api.util.TriState;
import org.geysermc.geyser.entity.type.Entity;
import org.geysermc.geyser.entity.type.player.PlayerEntity;
import org.geysermc.geyser.session.GeyserSession;

/**
 * LeafShield: Bedrock interact button raises the offhand shield without crouching.
 * Install next to LeafOffhand. Needs no Horizon change.
 */
public class LeafShield implements Extension {
    static final String PERMISSION = "leafshield.command.admin";

    volatile ShieldConfig config = new ShieldConfig();
    private final Map<GeyserConnection, Boolean> wrapped = new ConcurrentHashMap<>();

    @Override
    public String rootCommand() {
        return "leafshield";
    }

    @Subscribe
    public void onPostInitialize(GeyserPostInitializeEvent ignored) {
        Path file = this.dataFolder().resolve("config.properties");
        try {
            this.config.writeDefaultsIfMissing(file);
            this.config = ShieldConfig.load(file);
        } catch (IOException e) {
            this.logger().error("LeafShield could not read " + file + ", using defaults: " + e);
        }
        this.logger().info("LeafShield loaded: interact = raise offhand shield (enabled=" + this.config.enabled
            + ", hold-timeout-ms=" + this.config.holdTimeoutMs + ", entity-click=" + this.config.entityMode + ")");
    }

    /** SessionJoinEvent fires after Geyser installed its UpstreamPacketHandler (LoginPacketHandler). */
    @Subscribe
    public void onJoin(SessionJoinEvent event) {
        if (!(event.connection() instanceof GeyserSession session)) {
            return;
        }
        BedrockServerSession bedrock = session.getUpstream().getSession();
        BedrockPacketHandler current = bedrock.getPacketHandler();
        if (current == null || PacketTap.isTap(current)) {
            return;
        }
        ShieldLogic logic = new ShieldLogic(new GeyserShieldPort(session), this.config, System::currentTimeMillis);
        String who = session.bedrockUsername();
        bedrock.setPacketHandler(PacketTap.wrap(current, logic,
            id -> {
                Entity e = session.getEntityCache().getEntityByGeyserId(id);
                return e instanceof PlayerEntity ? ShieldLogic.Target.ENTITY_PLAYER : ShieldLogic.Target.ENTITY_OTHER;
            },
            line -> this.logger().info("[" + who + "] " + line),
            () -> this.config.debug));
        this.wrapped.put(event.connection(), Boolean.TRUE);
    }

    @Subscribe
    public void onDisconnect(SessionDisconnectEvent event) {
        this.wrapped.remove(event.connection());
    }

    @Subscribe
    public void onRegisterPermissions(GeyserRegisterPermissionsEvent event) {
        event.register(PERMISSION, TriState.NOT_SET);
    }

    @Subscribe
    public void onDefineCommands(GeyserDefineCommandsEvent event) {
        event.register(Command.builder(this)
            .source(org.geysermc.geyser.api.command.CommandSource.class)
            .name("status")
            .description("Show LeafShield settings and how many Bedrock sessions it tracks.")
            .permission(PERMISSION)
            .executor((source, command, args) -> source.sendMessage("LeafShield enabled=" + this.config.enabled
                + " hold-timeout-ms=" + this.config.holdTimeoutMs + " entity-click=" + this.config.entityMode
                + " block-click=" + this.config.blockClick + " offhand-consumables=" + this.config.offhandConsumables
                + " debug=" + this.config.debug + " sessions=" + this.wrapped.size()))
            .build());
        event.register(Command.builder(this)
            .source(org.geysermc.geyser.api.command.CommandSource.class)
            .name("debug")
            .aliases(List.of("d"))
            .description("Toggle packet logging for the playtest: /leafshield debug")
            .permission(PERMISSION)
            .executor((source, command, args) -> {
                this.config.debug = !this.config.debug;
                source.sendMessage("LeafShield debug=" + this.config.debug);
            })
            .build());
    }
}
