package net.leafsmp.geyser.offhand;

import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.TimeUnit;

import org.geysermc.geyser.api.connection.GeyserConnection;
import org.geysermc.geyser.session.GeyserSession;

/**
 * Adapter over Geyser's internal {@link GeyserSession}. This is NOT public API: Geyser 2.12.2
 * has no sneak event, so the extension reads {@code isSneaking()} on the session's own event
 * loop. Kept in its own class so LeafOffhand still loads if Geyser renames these members.
 */
final class GeyserSneakSource implements SneakSource {
    private final GeyserSession session;

    private GeyserSneakSource(GeyserSession session) {
        this.session = session;
    }

    /** Null when the connection is not a real Geyser session. */
    static GeyserSneakSource of(GeyserConnection connection) {
        return connection instanceof GeyserSession s ? new GeyserSneakSource(s) : null;
    }

    @Override
    public boolean sneaking() {
        return session.isSneaking();
    }

    @Override
    public boolean closed() {
        return session.isClosed();
    }

    @Override
    public boolean onGround() {
        return session.getPlayerEntity().isOnGround();
    }

    @Override
    public void swap() {
        session.requestOffhandSwap();
    }

    @Override
    public void schedule(Runnable task, long delayMs) {
        try {
            session.scheduleInEventLoop(task, delayMs, TimeUnit.MILLISECONDS);
        } catch (RejectedExecutionException closing) {
            // The session is shutting down: the loop ends by itself.
        }
    }
}
