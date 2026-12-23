package net.leafsmp.geyser.offhand;

import java.lang.reflect.Proxy;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicInteger;

import org.geysermc.geyser.api.connection.GeyserConnection;
import org.geysermc.geyser.api.event.bedrock.ClientEmoteEvent;
import org.geysermc.geyser.api.extension.Extension;
import org.geysermc.geyser.event.GeyserEventBus;

/**
 * Fires ClientEmoteEvent through Geyser's real GeyserEventBus (from the
 * shipped Geyser-Velocity jar) and counts requestOffhandSwap() calls.
 * Mirrors BedrockEmoteTranslator: when gameplay.emotes-enabled is false the
 * event is cancelled BEFORE fire().
 *
 * Usage: java -cp Geyser-Velocity.jar:EmoteOffhand.jar:leafoffhand.jar:test-classes \
 *   net.leafsmp.geyser.offhand.EventBusHarness
 */
public final class EventBusHarness {
    private static int failures = 0;

    public static void main(String[] args) throws Exception {
        Class<?> official = Class.forName("org.geysermc.extension.emoteoffhand.EmoteOffhand");

        check("official EmoteOffhand, emotes-enabled=true", (Extension) official.getDeclaredConstructor().newInstance(), null, false, 1, false);
        check("official EmoteOffhand, emotes-enabled=false", (Extension) official.getDeclaredConstructor().newInstance(), null, true, 0, true);
        check("LeafOffhand, emotes-enabled=true", new LeafOffhand(), null, false, 1, true);
        check("LeafOffhand, emotes-enabled=false", new LeafOffhand(), null, true, 1, true);

        LeafOffhand deferring = new LeafOffhand();
        deferring.emoteSwap = false; // what onPostInitialize does when EmoteOffhand is loaded
        check("BOTH installed, LeafOffhand deferring, emotes-enabled=true",
            (Extension) official.getDeclaredConstructor().newInstance(), deferring, false, 1, false);
        // Informational: without the guard the result depends on subscriber order
        // (2 swaps = no net swap, or 1 if LeafOffhand cancels first). Not counted.
        check("INFO both installed, no deferral (order-dependent)",
            (Extension) official.getDeclaredConstructor().newInstance(), new LeafOffhand(), false, -1, true);

        System.out.println(failures == 0 ? "HARNESS PASS" : "HARNESS FAIL: " + failures);
        System.exit(failures == 0 ? 0 : 1);
    }

    private static void check(String label, Extension first, Extension second, boolean preCancel,
                              int wantSwaps, boolean wantCancelledAfter) {
        GeyserEventBus bus = new GeyserEventBus();
        bus.register(first, first);
        if (second != null) {
            bus.register(second, second);
        }
        AtomicInteger swaps = new AtomicInteger();
        GeyserConnection conn = (GeyserConnection) Proxy.newProxyInstance(
            EventBusHarness.class.getClassLoader(), new Class<?>[] {GeyserConnection.class},
            (proxy, method, a) -> {
                if (method.getName().equals("requestOffhandSwap")) {
                    swaps.incrementAndGet();
                    return null;
                }
                if (method.getName().equals("toString")) return "harness-connection";
                if (method.getName().equals("hashCode")) return 1;
                if (method.getName().equals("equals")) return proxy == a[0];
                Class<?> r = method.getReturnType();
                if (r == boolean.class) return false;
                if (r.isPrimitive() && r != void.class) return 0;
                return null;
            });
        ClientEmoteEvent event = new ClientEmoteEvent(conn, UUID.randomUUID().toString());
        if (preCancel) {
            event.setCancelled(true);
        }
        bus.fire(event);
        boolean info = wantSwaps < 0;
        boolean ok = info || (swaps.get() == wantSwaps && event.isCancelled() == wantCancelledAfter);
        if (!ok) failures++;
        System.out.printf("%s %-62s swaps=%d (want %d) cancelledAfter=%b (want %b)%n",
            info ? "INFO" : ok ? "PASS" : "FAIL", label, swaps.get(), wantSwaps, event.isCancelled(), wantCancelledAfter);
    }
}
