package dev.fullmoon.client;

import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.SocketTimeoutException;
import java.nio.charset.StandardCharsets;
import java.util.LinkedHashSet;
import java.util.Set;
import java.util.concurrent.ArrayBlockingQueue;

import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.fabricmc.fabric.api.client.message.v1.ClientReceiveMessageEvents;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.components.toasts.SystemToast;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.contents.TranslatableContents;

/** No player names, chat, coordinates or server addresses cross the launcher boundary. */
public final class ClipEvents {
    private static final ArrayBlockingQueue<String> OUT = new ArrayBlockingQueue<>(32);
    private static final SystemToast.SystemToastId TOAST = new SystemToast.SystemToastId(3000L);
    private static boolean dead;
    private static boolean critical;

    private ClipEvents() {}

    static void register() {
        String address = System.getenv("FULLMOON_CLIP_CHANNEL");
        if (address == null || !address.matches("[0-9]{1,5}:[0-9a-f]{32}")) return;
        String[] parts = address.split(":");
        Thread.ofPlatform().daemon().name("Fullmoon clips").start(() -> run(Integer.parseInt(parts[0]), parts[1]));
        ClientTickEvents.END_CLIENT_TICK.register(client -> {
            if (client.player == null) {
                dead = critical = false;
                return;
            }
            float hp = client.player.getHealth();
            if (!dead && hp <= 0) OUT.offer("death");
            if (critical && hp >= 10) OUT.offer("clutch");
            dead = hp <= 0;
            critical = !dead && hp < 10 && (critical || hp <= 2);
        });
        ClientReceiveMessageEvents.GAME.register((message, overlay) -> {
            var player = Minecraft.getInstance().player;
            if (player == null || !(message.getContents() instanceof TranslatableContents tr)) return;
            String kind = ClipEventRules.fromMessageWithAliases(
                tr.getKey(), tr.getArgs(), player.getName().getString(), selfAliases(),
                player.getHealth(), player.getUUID());
            if (kind != null) OUT.offer(kind);
        });
    }

    /**
     * Every name the client can confirm as this player: profile name, rendered display name and
     * player-list display name. Leaves of a decorated name are deliberately not promoted, so a
     * shared team prefix or rank never becomes a match key.
     */
    private static Set<String> selfAliases() {
        Set<String> aliases = new LinkedHashSet<>();
        var player = Minecraft.getInstance().player;
        if (player == null) return aliases;
        ClipEventRules.collectAliases(player.getName(), aliases);
        ClipEventRules.collectAliases(player.getDisplayName(), aliases);
        var connection = Minecraft.getInstance().getConnection();
        if (connection != null) {
            var info = connection.getPlayerInfo(player.getUUID());
            if (info != null) ClipEventRules.collectAliases(info.getTabListDisplayName(), aliases);
        }
        return aliases;
    }

    /** Only accepted server notices; never inspect players' free-form chat. */
    public static void notice(String id) {
        String kind = ClipEventRules.fromNotice(id, selfAliases());
        if (kind != null) OUT.offer(kind);
    }

    private static void run(int port, String key) {
        try (DatagramSocket socket = new DatagramSocket()) {
            socket.connect(InetAddress.getByName("127.0.0.1"), port);
            socket.setSoTimeout(150);
            OUT.offer("hello");
            byte[] buffer = new byte[64];
            while (!Thread.currentThread().isInterrupted()) {
                String kind;
                while ((kind = OUT.poll()) != null) {
                    byte[] data = (key + ":" + kind).getBytes(StandardCharsets.US_ASCII);
                    socket.send(new DatagramPacket(data, data.length));
                }
                DatagramPacket packet = new DatagramPacket(buffer, buffer.length);
                try {
                    socket.receive(packet);
                } catch (SocketTimeoutException timeout) {
                    continue;
                }
                String response = new String(buffer, 0, packet.getLength(), StandardCharsets.US_ASCII);
                if (!response.equals("saved") && !response.equals("failed")) continue;
                Minecraft game = Minecraft.getInstance();
                game.execute(() -> SystemToast.addOrUpdate(game.getToastManager(), TOAST,
                    Component.literal("Fullmoon"), Component.translatable("fullmoon.clip." + response)));
            }
        } catch (IOException disconnected) {
            // Closing the launcher must not take down an active game.
        }
    }
}
