package dev.ticklaw.watch;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;

public final class StatusTest {
    public static void main(String[] args) {
        Status s = Status.parse(message(2, 2, 2, session(3, 200, "café"), session(2, 5, "api")));
        check("buzzes", s.buzzes == 2);
        check("sessions", s.sessions.length == 2);
        check("state", s.sessions[0].state == Status.WAITING && !s.sessions[0].busy());
        check("minutes", s.sessions[0].minutes == 200);
        check("project", s.sessions[0].project.equals("café") && s.sessions[1].project.equals("api"));
        check("no session", Status.parse(message(2, 0, 0)).sessions.length == 0);
        check("too many buzzes", Status.parse(message(2, 100, 0)).buzzes == 5);
        check("other version", Status.parse(message(1, 0, 0)) == null);
        check("unknown state", Status.parse(message(2, 0, 1, session(6, 0, "a"))) == null);
        check("missing session", Status.parse(message(2, 0, 2, session(1, 0, "a"))) == null);
        check("too many sessions", Status.parse(message(2, 0, 7)) == null);
        check("negative count", Status.parse(message(2, 0, -1)) == null);
        byte[] cut = message(2, 0, 1, session(1, 0, "shop"));
        check("cut name", Status.parse(java.util.Arrays.copyOf(cut, cut.length - 1)) == null);
        check("good night", Status.isGoodNight(new byte[] {0}) && Status.parse(new byte[] {0}) == null);
        check("not good night", !Status.isGoodNight(message(2, 0, 0)) && !Status.isGoodNight(new byte[] {2}));
        check("nothing", Status.parse(null) == null && Status.parse(new byte[2]) == null);
        check("signal", Status.signal(new byte[] {1, -72}) == -72 && Status.parse(new byte[] {1, -72}) == null);
        check("not a signal", Status.signal(new byte[] {1, 5}) == Status.NO_SIGNAL
                && Status.signal(new byte[] {0}) == Status.NO_SIGNAL && Status.signal(message(2, 0, 0)) == Status.NO_SIGNAL);
        check("bars", Status.bars(-55) == 4 && Status.bars(-75) == 2 && Status.bars(-95) == 0);
    }

    private static byte[] session(int state, int minutes, String project) {
        byte[] name = project.getBytes(StandardCharsets.UTF_8);
        byte[] data = new byte[3 + name.length];
        data[0] = (byte) state;
        data[1] = (byte) minutes;
        data[2] = (byte) name.length;
        System.arraycopy(name, 0, data, 3, name.length);
        return data;
    }

    private static byte[] message(int version, int buzzes, int count, byte[]... sessions) {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        out.write(version);
        out.write(buzzes);
        out.write(count);
        for (byte[] s : sessions) out.write(s, 0, s.length);
        return out.toByteArray();
    }

    private static void check(String name, boolean ok) {
        if (!ok) throw new AssertionError(name);
        System.out.println("ok " + name);
    }
}
