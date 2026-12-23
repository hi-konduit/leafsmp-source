package net.leafsmp.geyser.shield;

import java.util.function.LongSupplier;

/**
 * Per-session decision logic: Bedrock interact button -> Java offhand use.
 *
 * <p>Java's client tries the main hand first, then the offhand
 * ({@code Minecraft.startUseItem}). Geyser only sends the main-hand
 * {@code ServerboundUseItemPacket}, and Horizon uses exactly the hand the packet names
 * (see BEDROCK-SHIELD-REPORT.md section 2). This class adds the missing second step.
 *
 * <p>Not thread safe. Call it only from the session's network thread.
 */
public final class ShieldLogic {
    /** What the player aimed at when the interact signal arrived. */
    public enum Target { AIR, BLOCK, ENTITY_PLAYER, ENTITY_OTHER }

    /** What {@link #onUse} did. Tests assert on this. */
    public enum Result {
        RAISED, RENEWED, ATE, DISABLED, SNEAK_OWNS, MAINHAND_USES, MAINHAND_ACTS_ON_BLOCK,
        BLOCK_INTERACTIVE, BLOCK_DISABLED, ENTITY_DISABLED, HANDS_BUSY, COOLDOWN,
        ALREADY_BLOCKING, ALREADY_USING, NO_OFFHAND_USE
    }

    private final ShieldPort port;
    private final ShieldConfig cfg;
    private final LongSupplier clock;
    private boolean raised;
    private long deadline;

    public ShieldLogic(ShieldPort port, ShieldConfig cfg, LongSupplier clock) {
        this.port = port;
        this.cfg = cfg;
        this.clock = clock;
    }

    public boolean raisedByUs() {
        return this.raised;
    }

    /** The interact button went down (or repeated) with the given target. */
    public Result onUse(Target target, int bx, int by, int bz) {
        if (!this.cfg.enabled) {
            return Result.DISABLED;
        }
        // Crouch-to-block stays Geyser's job; it also keeps working as the fallback.
        if (this.port.sneaking()) {
            return Result.SNEAK_OWNS;
        }
        if (this.port.handsBusy()) {
            return Result.HANDS_BUSY;
        }
        String main = this.port.mainHandId();
        if (!ItemClass.passive(main, this.cfg.extraPassive)) {
            return Result.MAINHAND_USES;
        }
        switch (target) {
            case BLOCK:
                if (!this.cfg.blockClick) {
                    return Result.BLOCK_DISABLED;
                }
                if (ItemClass.actsOnBlocks(main)) {
                    return Result.MAINHAND_ACTS_ON_BLOCK;
                }
                if (this.port.interactiveBlockAt(bx, by, bz)) {
                    return Result.BLOCK_INTERACTIVE;
                }
                break;
            case ENTITY_PLAYER:
                if (this.cfg.entityMode == ShieldConfig.EntityMode.OFF) {
                    return Result.ENTITY_DISABLED;
                }
                break;
            case ENTITY_OTHER:
                if (this.cfg.entityMode != ShieldConfig.EntityMode.ALL) {
                    return Result.ENTITY_DISABLED;
                }
                break;
            default:
                break;
        }
        switch (this.port.offhandKind()) {
            case SHIELD:
                return this.shield();
            case CONSUMABLE:
                if (!this.cfg.offhandConsumables) {
                    return Result.NO_OFFHAND_USE;
                }
                if (this.port.usingItemFlag() || this.port.blockingFlag()) {
                    return Result.ALREADY_USING;
                }
                this.port.useOffhandConsumable();
                return Result.ATE;
            default:
                return Result.NO_OFFHAND_USE;
        }
    }

    private Result shield() {
        if (this.raised) {
            this.deadline = this.clock.getAsLong() + this.cfg.holdTimeoutMs;
            return Result.RENEWED;
        }
        if (this.port.blockingFlag()) {
            return Result.ALREADY_BLOCKING;
        }
        if (this.port.usingItemFlag()) {
            return Result.ALREADY_USING;
        }
        if (this.port.shieldOnCooldown()) {
            return Result.COOLDOWN;
        }
        if (!this.port.raiseOffhandShield()) {
            return Result.NO_OFFHAND_USE;
        }
        this.raised = true;
        this.deadline = this.clock.getAsLong() + this.cfg.holdTimeoutMs;
        return Result.RAISED;
    }

    /** The client reported that the use button was released ({@code ITEM_RELEASE}). */
    public boolean onRelease() {
        if (this.raised) {
            this.raised = false;
            this.port.lowerShield();
            return true;
        }
        return false;
    }

    /** The player swung or attacked. Geyser lowers a crouch block itself; this covers ours. */
    public boolean onSwing() {
        return this.onRelease();
    }

    /**
     * Runs once per Bedrock input tick ({@code PlayerAuthInputPacket}). Drops the
     * shield when the signal ran out, when the loadout changed, or when Geyser
     * already lowered it. Hands a block over to crouch-to-block when the player crouches.
     */
    public void onTick() {
        if (!this.raised) {
            return;
        }
        if (this.port.sneaking()) {
            // Geyser's crouch path now owns the raised shield and lowers it on uncrouch.
            this.raised = false;
            return;
        }
        if (!this.port.blockingFlag()) {
            // Geyser or Horizon lowered it (swing, axe hit, cooldown).
            this.raised = false;
            return;
        }
        boolean loadoutOk = this.port.offhandKind() == ShieldPort.OffhandKind.SHIELD
            && ItemClass.passive(this.port.mainHandId(), this.cfg.extraPassive);
        if (!loadoutOk || this.clock.getAsLong() >= this.deadline) {
            this.raised = false;
            this.port.lowerShield();
        }
    }
}
