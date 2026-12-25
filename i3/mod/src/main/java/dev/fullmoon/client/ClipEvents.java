package dev.fullmoon.client;

import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.SocketTimeoutException;
import java.nio.charset.StandardCharsets;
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
            Object[] args = tr.getArgs();
            String me = player.getName().getString();
            if (tr.getKey().startsWith("chat.type.advancement.") && matches(args, 0, me)) {
                OUT.offer("advancement");
            } else if (tr.getKey().startsWith("death.attack.") && matches(args, 1, me)) {
                OUT.offer(player.getHealth() <= 4 ? "clutch" : "kill");
            }
        });
    }

    private static boolean matches(Object[] args, int slot, String name) {
        if (args.length <= slot) return false;
        return name.equals(args[slot] instanceof Component c ? c.getString() : args[slot]);
    }

    /** Only accepted server notices; never inspect players' free-form chat. */
    public static void notice(String id) {
        String kind = switch (id.split("[.:/]", 2)[0]) {
            case "boss", "boss_kill" -> "boss";
            case "casino_win", "jackpot" -> "casino";
            case "rare_drop" -> "rare_drop";
            case "pvp_kill" -> "kill";
            case "highlight" -> "highlight";
            default -> null;
        };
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
