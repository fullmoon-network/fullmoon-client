package dev.fullmoon.client.ui;

import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.CharacterEvent;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.network.chat.Component;

import com.mojang.blaze3d.platform.InputConstants;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * A screen whose pointer, keyboard, text and wheel events all enter through one surface.
 *
 * <p>It is a page laid over another screen, so whether it holds the game still is not its own
 * decision: it is the decision of the screen it was laid over. The game's {@code isPauseScreen}
 * is true for any screen that pauses — the pause screen, a dialog, a container — and false for
 * the ones that do not — the title screen, chat, the death screen. A surface follows what it was
 * opened from, so a page opened from the in-game menu keeps a single-player world paused, exactly
 * as the game's own child screens do, while the same page opened from the world itself (a keybind,
 * no menu behind it) leaves the world running.
 */
public abstract class SurfaceScreen extends Screen {
    private static final Logger LOG = LoggerFactory.getLogger("Fullmoon/Screen");

    protected final Surface surface = new Surface();

    /** The screen this one was opened over, or null when the client opened it for itself. */
    protected final Screen parent;

    protected SurfaceScreen(Screen parent, Component title) {
        super(title);
        this.parent = parent;
    }

    /**
     * The pause state of the page under this one: a surface holds the game still when what it
     * stands on does, and a surface standing on nothing holds nothing. One rule for every page,
     * because a page that answered for itself is how a single-player world came back to life
     * behind the menu.
     */
    @Override
    public boolean isPauseScreen() {
        return parent != null && parent.isPauseScreen();
    }

    /** One line per opening, so a capture can be paired with the screen it shows. */
    @Override
    public void added() {
        super.added();
        LOG.info("Opened {} screen", getClass().getSimpleName());
    }

    @Override
    public void mouseMoved(double mouseX, double mouseY) {
        surface.pointer(mouseX, mouseY);
    }

    @Override
    public final boolean mouseClicked(MouseButtonEvent event, boolean doubleClick) {
        if (event.button() != InputConstants.MOUSE_BUTTON_LEFT) {
            return super.mouseClicked(event, doubleClick);
        }
        return surface.press(event.x(), event.y()) || super.mouseClicked(event, doubleClick);
    }

    @Override
    public final boolean mouseReleased(MouseButtonEvent event) {
        return surface.release(event.x(), event.y()) || super.mouseReleased(event);
    }

    @Override
    public final boolean mouseDragged(MouseButtonEvent event, double dragX, double dragY) {
        if (surface.captured() == null) {
            return super.mouseDragged(event, dragX, dragY);
        }
        surface.pointer(event.x(), event.y());
        return true;
    }

    @Override
    public final boolean mouseScrolled(double mouseX, double mouseY, double scrollX,
            double scrollY) {
        return surface.scroll(mouseX, mouseY, scrollY) || scrolled(mouseX, mouseY, scrollY)
            || super.mouseScrolled(mouseX, mouseY, scrollX, scrollY);
    }

    /** A wheel turn no control took; the screen's own, if it scrolls. */
    protected boolean scrolled(double mouseX, double mouseY, double amount) {
        return false;
    }

    @Override
    public boolean keyPressed(KeyEvent event) {
        return surface.key(Chord.from(event)) || super.keyPressed(event);
    }

    @Override
    public final boolean charTyped(CharacterEvent event) {
        return surface.type(event.codepoint()) || super.charTyped(event);
    }
}
