// A plain Java web service with no tracing code, run under the OpenTelemetry Java agent:
//
//   java -javaagent:opentelemetry-javaagent.jar -cp classes Orders
//
// examples/otel/check.py fetches the agent and points it at a sandbox glintd.
//
//   GET /orders/1  200
//   GET /boom      500: an IllegalStateException the handler lets escape
//   GET /logged    200: an error the handler caught and logged with java.util.logging
import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpServer;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.util.logging.Level;
import java.util.logging.Logger;

public class Orders {
    private static final Logger LOG = Logger.getLogger("orders");

    static int total(int items) {
        if (items == 0) {
            throw new IllegalStateException("cart has no items");
        }
        return 1200 / items;
    }

    static void reply(HttpExchange ex, int status, String body) throws IOException {
        byte[] b = body.getBytes(StandardCharsets.UTF_8);
        ex.sendResponseHeaders(status, b.length);
        ex.getResponseBody().write(b);
        ex.close();
    }

    public static void main(String[] args) throws IOException {
        int port = Integer.parseInt(System.getenv().getOrDefault("PORT", "8080"));
        HttpServer server = HttpServer.create(new InetSocketAddress("127.0.0.1", port), 0);
        server.createContext("/orders", ex -> reply(ex, 200, "{\"total\":" + total(1) + "}"));
        server.createContext("/boom", ex -> {
            try {
                reply(ex, 200, "{\"total\":" + total(0) + "}");
            } catch (IllegalStateException e) {
                reply(ex, 500, "failed");
                throw e;
            }
        });
        server.createContext("/logged", ex -> {
            try {
                Integer.parseInt("rates");
            } catch (NumberFormatException e) {
                LOG.log(Level.SEVERE, "could not refresh exchange rates", e);
            }
            reply(ex, 200, "ok");
        });
        server.start();
        System.out.println("listening on " + port);
    }
}
