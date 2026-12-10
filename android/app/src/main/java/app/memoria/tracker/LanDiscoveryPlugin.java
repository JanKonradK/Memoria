package app.memoria.tracker;

import com.getcapacitor.JSArray;
import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.InterfaceAddress;
import java.net.NetworkInterface;
import java.net.SocketTimeoutException;
import java.nio.charset.StandardCharsets;
import java.util.Enumeration;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONObject;

/**
 * Finds Memoria PCs on the same Wi-Fi using a single UDP probe on port 17820,
 * so the user can tap their PC instead of typing an IP address.
 */
@CapacitorPlugin(name = "LanDiscovery")
public class LanDiscoveryPlugin extends Plugin {
    private static final int LAN_PORT = 17820;
    private static final byte[] PROBE = "MEMORIA-DISCOVER-V1".getBytes(StandardCharsets.UTF_8);
    private static final int LISTEN_MS = 1200;
    private static final int MAX_RESULTS = 8;
    private final ExecutorService executor = Executors.newSingleThreadExecutor();

    @Override
    protected void handleOnDestroy() {
        executor.shutdownNow();
        super.handleOnDestroy();
    }

    @PluginMethod
    public void discover(PluginCall call) {
        executor.execute(() -> {
            Map<String, JSObject> found = new LinkedHashMap<>();
            try (DatagramSocket socket = new DatagramSocket()) {
                socket.setBroadcast(true);
                socket.setSoTimeout(300);

                for (InetAddress target : broadcastTargets()) {
                    try {
                        DatagramPacket packet = new DatagramPacket(PROBE, PROBE.length, target, LAN_PORT);
                        socket.send(packet);
                    } catch (Exception ignored) {
                        // A single interface failing should not stop other targets.
                    }
                }

                long deadline = System.currentTimeMillis() + LISTEN_MS;
                byte[] buffer = new byte[1024];
                while (System.currentTimeMillis() < deadline && found.size() < MAX_RESULTS) {
                    int remaining = (int) Math.max(100, deadline - System.currentTimeMillis());
                    socket.setSoTimeout(Math.min(300, remaining));
                    DatagramPacket response = new DatagramPacket(buffer, buffer.length);
                    try {
                        socket.receive(response);
                    } catch (SocketTimeoutException timeout) {
                        continue;
                    }
                    String ip = response.getAddress() != null ? response.getAddress().getHostAddress() : null;
                    if (ip == null || !isPrivateIpv4(response.getAddress())) continue;
                    String text = new String(response.getData(), response.getOffset(), response.getLength(), StandardCharsets.UTF_8);
                    try {
                        JSONObject body = new JSONObject(text);
                        if (!"memoria-pc".equals(body.optString("kind"))) continue;
                        String fingerprint = body.optString("fingerprint", "");
                        if (!fingerprint.matches("^[a-f0-9]{64}$")) continue;
                        int port = body.optInt("port", LAN_PORT);
                        if (port < 1 || port > 65535) continue;
                        String name = body.optString("name", "PC").trim();
                        if (name.isEmpty()) name = "PC";
                        if (name.length() > 60) name = name.substring(0, 60);
                        boolean pairing = body.optBoolean("pairing", false);
                        JSObject item = new JSObject();
                        item.put("name", name);
                        item.put("host", "http://" + ip + ":" + port);
                        item.put("fingerprint", fingerprint);
                        item.put("pairing", pairing);
                        found.put(fingerprint, item);
                    } catch (Exception ignored) {
                        // Ignore malformed replies from unrelated devices.
                    }
                }
            } catch (Exception ignored) {
                // Discovery is best-effort; manual entry and QR remain available.
            }

            JSArray devices = new JSArray();
            for (JSObject item : found.values()) {
                devices.put(item);
            }
            JSObject result = new JSObject();
            result.put("devices", devices);
            call.resolve(result);
        });
    }

    private static Set<InetAddress> broadcastTargets() {
        Set<InetAddress> targets = new HashSet<>();
        try {
            targets.add(InetAddress.getByName("255.255.255.255"));
        } catch (Exception ignored) {}
        try {
            Enumeration<NetworkInterface> interfaces = NetworkInterface.getNetworkInterfaces();
            while (interfaces != null && interfaces.hasMoreElements()) {
                NetworkInterface iface = interfaces.nextElement();
                if (iface.isLoopback() || !iface.isUp()) continue;
                for (InterfaceAddress addr : iface.getInterfaceAddresses()) {
                    InetAddress broadcast = addr.getBroadcast();
                    if (broadcast instanceof Inet4Address) {
                        targets.add(broadcast);
                    }
                }
            }
        } catch (Exception ignored) {}
        return targets;
    }

    private static boolean isPrivateIpv4(InetAddress address) {
        if (!(address instanceof Inet4Address)) return false;
        byte[] b = address.getAddress();
        int first = b[0] & 0xFF;
        int second = b[1] & 0xFF;
        return first == 10
            || (first == 192 && second == 168)
            || (first == 172 && second >= 16 && second <= 31)
            || (first == 100 && second >= 64 && second <= 127);
    }
}
