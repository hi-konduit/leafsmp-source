package net.leafsmp.geyser.shield;

import org.cloudburstmc.protocol.bedrock.data.entity.EntityFlag;
import org.geysermc.geyser.inventory.GeyserItemStack;
import org.geysermc.geyser.inventory.PlayerInventory;
import org.geysermc.geyser.item.Items;
import org.geysermc.geyser.registry.BlockRegistries;
import org.geysermc.geyser.session.GeyserSession;
import org.geysermc.mcprotocollib.protocol.data.game.entity.player.Hand;
import org.geysermc.mcprotocollib.protocol.data.game.item.component.DataComponentTypes;

/**
 * Adapter over Geyser 2.12.2 internals. Every call below was read from bytecode:
 * {@code GeyserSession.useItem(Hand)} (sends {@code ServerboundUseItemPacket}),
 * {@code releaseItem()} (sends {@code RELEASE_USE_ITEM}), {@code isSneaking()},
 * {@code isHandsBusy()}, {@code WorldCache.hasCooldown(GeyserItemStack)}.
 */
final class GeyserShieldPort implements ShieldPort {
    private final GeyserSession session;

    GeyserShieldPort(GeyserSession session) {
        this.session = session;
    }

    @Override
    public String mainHandId() {
        GeyserItemStack main = this.session.getPlayerInventory().getItemInHand();
        return main.isEmpty() ? "" : main.asItem().javaIdentifier().toString();
    }

    @Override
    public OffhandKind offhandKind() {
        GeyserItemStack off = this.session.getPlayerInventory().getOffhand();
        if (off.isEmpty()) {
            return OffhandKind.EMPTY;
        }
        if (off.is(Items.SHIELD)) {
            return OffhandKind.SHIELD;
        }
        if (off.getComponent(DataComponentTypes.CONSUMABLE) != null) {
            return OffhandKind.CONSUMABLE;
        }
        return OffhandKind.OTHER;
    }

    @Override
    public boolean sneaking() {
        return this.session.isSneaking();
    }

    @Override
    public boolean blockingFlag() {
        return this.session.getPlayerEntity().getFlag(EntityFlag.BLOCKING);
    }

    @Override
    public boolean usingItemFlag() {
        return this.session.getPlayerEntity().getFlag(EntityFlag.USING_ITEM);
    }

    @Override
    public boolean shieldOnCooldown() {
        PlayerInventory inv = this.session.getPlayerInventory();
        return this.session.getWorldCache().hasCooldown(inv.getOffhand());
    }

    @Override
    public boolean handsBusy() {
        return this.session.isHandsBusy() || this.session.getPlayerEntity().isInsideScaffolding();
    }

    @Override
    public boolean raiseOffhandShield() {
        // Mirrors the offhand branch of GeyserSession.attemptToBlock(), without its sneak gate.
        this.session.useItem(Hand.OFF_HAND);
        this.session.getPlayerEntity().setFlag(EntityFlag.BLOCKING, true);
        this.session.getPlayerEntity().updateBedrockMetadata();
        return true;
    }

    @Override
    public void useOffhandConsumable() {
        this.session.useItem(Hand.OFF_HAND);
    }

    @Override
    public void lowerShield() {
        this.session.getPlayerEntity().setFlag(EntityFlag.BLOCKING, false);
        this.session.releaseItem();
        this.session.getPlayerEntity().updateBedrockMetadata();
    }

    @Override
    public void releaseUse() {
        this.session.releaseItem();
    }

    @Override
    public boolean interactiveBlockAt(int x, int y, int z) {
        int state = this.session.getGeyser().getWorldManager().getBlockAt(this.session, x, y, z);
        return BlockRegistries.INTERACTIVE.get().get(state);
    }
}
