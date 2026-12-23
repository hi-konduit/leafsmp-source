package net.leafsmp.geyser.shield;

import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.function.BooleanSupplier;
import java.util.function.Consumer;
import java.util.function.LongFunction;

import org.cloudburstmc.math.vector.Vector3i;
import org.cloudburstmc.protocol.bedrock.data.PlayerAuthInputData;
import org.cloudburstmc.protocol.bedrock.data.inventory.transaction.InventoryTransactionType;
import org.cloudburstmc.protocol.bedrock.packet.BedrockPacketHandler;
import org.cloudburstmc.protocol.bedrock.packet.InventoryTransactionPacket;
import org.cloudburstmc.protocol.bedrock.packet.PlayerAuthInputPacket;

/**
 * Wraps the session's {@link BedrockPacketHandler} so LeafShield sees the packets
 * Geyser's API does not expose. Geyser's own handler always runs first, so the
 * Java packet order matches a Java client: {@code UseItem(MAIN_HAND)}, then ours
 * {@code UseItem(OFF_HAND)}.
 */
public final class PacketTap implements InvocationHandler {
    private final BedrockPacketHandler delegate;
    private final ShieldLogic logic;
    private final LongFunction<ShieldLogic.Target> entityKind;
    private final Consumer<String> debug;
    private final BooleanSupplier debugOn;
    private boolean faulted;

    private PacketTap(BedrockPacketHandler delegate, ShieldLogic logic, LongFunction<ShieldLogic.Target> entityKind,
                      Consumer<String> debug, BooleanSupplier debugOn) {
        this.delegate = delegate;
        this.logic = logic;
        this.entityKind = entityKind;
        this.debug = debug;
        this.debugOn = debugOn;
    }

    /** Returns a handler that forwards everything to {@code delegate} and observes two packet types. */
    public static BedrockPacketHandler wrap(BedrockPacketHandler delegate, ShieldLogic logic,
                                            LongFunction<ShieldLogic.Target> entityKind,
                                            Consumer<String> debug, BooleanSupplier debugOn) {
        PacketTap tap = new PacketTap(delegate, logic, entityKind, debug, debugOn);
        return (BedrockPacketHandler) Proxy.newProxyInstance(PacketTap.class.getClassLoader(),
            new Class<?>[] {BedrockPacketHandler.class}, tap);
    }

    /** True when {@code handler} is one of ours (so the extension never wraps twice). */
    public static boolean isTap(Object handler) {
        return handler != null && Proxy.isProxyClass(handler.getClass())
            && Proxy.getInvocationHandler(handler) instanceof PacketTap;
    }

    @Override
    public Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
        Object result;
        try {
            result = method.invoke(this.delegate, args);
        } catch (InvocationTargetException e) {
            throw e.getCause();
        }
        if (args != null && args.length == 1 && "handle".equals(method.getName()) && !this.faulted) {
            try {
                if (args[0] instanceof InventoryTransactionPacket p) {
                    this.onTransaction(p);
                } else if (args[0] instanceof PlayerAuthInputPacket p) {
                    this.onAuthInput(p);
                }
            } catch (RuntimeException | LinkageError e) {
                // Never break Geyser's packet loop. One bad tick disables the tap for this session.
                this.faulted = true;
                this.debug.accept("LeafShield disabled for this session after: " + e);
            }
        }
        return result;
    }

    private void onTransaction(InventoryTransactionPacket p) {
        InventoryTransactionType type = p.getTransactionType();
        int action = p.getActionType();
        if (type == InventoryTransactionType.ITEM_USE) {
            // 0 = click block, 1 = click air (Geyser BedrockInventoryTransactionTranslator, tableswitch 0..3)
            if (action == 1) {
                this.log("ITEM_USE air", this.logic.onUse(ShieldLogic.Target.AIR, 0, 0, 0));
            } else if (action == 0) {
                Vector3i pos = p.getBlockPosition();
                this.log("ITEM_USE block", this.logic.onUse(ShieldLogic.Target.BLOCK, pos.getX(), pos.getY(), pos.getZ()));
            }
        } else if (type == InventoryTransactionType.ITEM_USE_ON_ENTITY) {
            // 0 = interact, 1 = attack (lookupswitch in the same translator)
            if (action == 0) {
                this.log("ITEM_USE_ON_ENTITY interact", this.logic.onUse(this.entityKind.apply(p.getRuntimeEntityId()), 0, 0, 0));
            } else if (action == 1) {
                this.say("ITEM_USE_ON_ENTITY attack -> " + (this.logic.onSwing() ? "lowered" : "no-op"));
            }
        } else if (type == InventoryTransactionType.ITEM_RELEASE) {
            this.say("ITEM_RELEASE action=" + action + " -> " + (this.logic.onRelease() ? "lowered" : "no-op"));
        }
    }

    private void onAuthInput(PlayerAuthInputPacket p) {
        if (this.debugOn.getAsBoolean()) {
            if (p.getInputData().contains(PlayerAuthInputData.START_USING_ITEM)) {
                this.say("input START_USING_ITEM");
            }
            if (p.getInputData().contains(PlayerAuthInputData.START_SNEAKING)) {
                this.say("input START_SNEAKING");
            }
            if (p.getInputData().contains(PlayerAuthInputData.STOP_SNEAKING)) {
                this.say("input STOP_SNEAKING");
            }
        }
        if (p.getInputData().contains(PlayerAuthInputData.MISSED_SWING)) {
            this.logic.onSwing();
        }
        this.logic.onTick();
    }

    private void log(String what, ShieldLogic.Result result) {
        this.say(what + " -> " + result);
    }

    private void say(String text) {
        if (this.debugOn.getAsBoolean()) {
            this.debug.accept(text);
        }
    }
}
