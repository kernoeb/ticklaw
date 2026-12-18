package dev.ticklaw.watch;

import java.nio.charset.StandardCharsets;

/**
 * One message from the computer: version, buzzes, number of sessions, then for each session its state, its minutes,
 * the length of its name and its name in UTF-8. The most important session comes first.
 */
final class Status {
    static final int SLEEPING = 0;
    static final int THINKING = 1;
    static final int WORKING = 2;
    static final int WAITING = 3;
    static final int DONE = 4;
    static final int FAILED = 5;
    /** The minutes fit in one byte, so this value means "this long or more". */
    static final int MOST_MINUTES = 255;
    static final Status NONE = new Status(0, new Session[0]);

    /** Sent alone when the computer goes to sleep. A status has 3 bytes or more. */
    private static final byte GOOD_NIGHT = 0;
    private static final int VERSION = 2;
    private static final int HEADER = 3;
    private static final int SESSION_HEADER = 3;
    private static final int MAX_BUZZES = 5;
    private static final int MAX_SESSIONS = 6;

    final int buzzes;
    final Session[] sessions;

    static final class Session {
        final int state;
        final int minutes;
        final String project;

        Session(int state, int minutes, String project) {
            this.state = state;
            this.minutes = minutes;
            this.project = project;
        }

        boolean busy() {
            return state == THINKING || state == WORKING;
        }
    }

    private Status(int buzzes, Session[] sessions) {
        this.buzzes = buzzes;
        this.sessions = sessions;
    }

    static boolean isGoodNight(byte[] data) {
        return data != null && data.length == 1 && data[0] == GOOD_NIGHT;
    }

    /** Returns null when the message is not valid. */
    static Status parse(byte[] data) {
        if (data == null || data.length < HEADER || data[0] != VERSION || data[2] < 0 || data[2] > MAX_SESSIONS) {
            return null;
        }
        Session[] sessions = new Session[data[2]];
        int at = HEADER;
        for (int i = 0; i < sessions.length; i++) {
            if (at + SESSION_HEADER > data.length) {
                return null;
            }
            int state = data[at];
            int length = data[at + 2] & 0xFF;
            int name = at + SESSION_HEADER;
            if (state <= SLEEPING || state > FAILED || name + length > data.length) {
                return null;
            }
            sessions[i] = new Session(state, data[at + 1] & 0xFF, new String(data, name, length, StandardCharsets.UTF_8));
            at = name + length;
        }
        return new Status(Math.max(0, Math.min(MAX_BUZZES, data[1])), sessions);
    }
}
