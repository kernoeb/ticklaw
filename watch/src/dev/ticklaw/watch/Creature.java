package dev.ticklaw.watch;

import android.graphics.Canvas;
import android.graphics.Paint;

/** The pixel mascot: a wide body, two arms and four legs. Holes in the body make the eyes. */
final class Creature {
    static final int WIDTH = 16;

    private static final int BODY_LEFT = 2;
    private static final int BODY_RIGHT = 13;
    private static final int BODY_HEIGHT = 8;
    private static final int ARM = 4;
    private static final int[] LEGS = {3, 5, 10, 12};
    private static final int LEFT_EYE = 4;
    // An even frame, so it ends on its feet.
    private static final int LAST_JUMP = 8;

    // Holes around the left eye. The right eye is the mirror image.
    private static final int[][] OPEN = {{0, 2}, {0, 3}};
    private static final int[][] CLOSED = {{-1, 3}, {0, 3}, {1, 3}};
    private static final int[][] HAPPY = {{-1, 1}, {0, 2}, {1, 3}, {0, 4}, {-1, 5}};
    private static final int[][] CROSSED = {{-1, 2}, {1, 2}, {0, 3}, {-1, 4}, {1, 4}};

    private static final int[][] Z = {{0, 0}, {1, 0}, {2, 0}, {3, 0}, {2, 1}, {1, 2}, {0, 3}, {1, 3}, {2, 3}, {3, 3}};

    private static final int MINT = 0xFF6FBF9B;
    private static final int AMBER = 0xFFE0A84A;
    private static final int RED = 0xFFC4605A;
    private static final int GREY = 0xFF5E6E68;

    private final Paint paint = new Paint();

    /** Time before the next frame, in milliseconds, or 0 to stay still. It only moves when something happens. */
    static long delay(int state, int frame) {
        switch (state) {
            case Status.WORKING: return 200;
            case Status.WAITING: return 300;
            case Status.THINKING: return 500;
            case Status.DONE: return frame < LAST_JUMP ? 300 : 0;
            default: return 0;
        }
    }

    void draw(Canvas canvas, int state, int frame, float left, float top, float size) {
        boolean odd = frame % 2 == 1;
        paint.setColor(color(state));
        // Lower than the exact middle, because its thin legs make it look too high. A finished task makes it jump.
        float y = top + (state == Status.DONE && odd ? 0 : 2) * size;

        int[][] eye = eye(state, frame);
        int look = state == Status.THINKING ? -1 : 0;
        for (int row = 0; row < BODY_HEIGHT; row++) {
            for (int x = BODY_LEFT; x <= BODY_RIGHT; x++) {
                if (!hole(eye, x, row - look)) {
                    block(canvas, x, row, 1, 1, left, y, size);
                }
            }
        }
        for (int i = 0; i < LEGS.length; i++) {
            // Two legs out of four lift in turn while it works.
            boolean lifted = state == Status.WORKING && (i % 2 == 0) == odd;
            block(canvas, LEGS[i], BODY_HEIGHT, 1, lifted ? 1 : 2, left, y, size);
        }
        block(canvas, 0, leftArm(state, odd), 2, 2, left, y, size);
        block(canvas, BODY_RIGHT + 1, rightArm(state, odd), 2, 2, left, y, size);
        sign(canvas, state, frame, left, y, size);
    }

    private static int leftArm(int state, boolean odd) {
        if (state == Status.WORKING) return odd ? ARM - 1 : ARM + 1;
        return state == Status.DONE && odd ? ARM - 2 : ARM;
    }

    private static int rightArm(int state, boolean odd) {
        if (state == Status.WORKING) return odd ? ARM + 1 : ARM - 1;
        if (state == Status.WAITING) return odd ? -1 : 2;
        return state == Status.DONE && odd ? ARM - 2 : ARM;
    }

    private void sign(Canvas canvas, int state, int frame, float left, float top, float size) {
        if (state == Status.SLEEPING) {
            for (int[] p : Z) {
                block(canvas, 17 + p[0], 1 + p[1], 1, 1, left, top, size);
            }
        } else if (state == Status.THINKING) {
            for (int i = 0; i <= frame % 3; i++) {
                block(canvas, 17 + 2 * i, 1, 1, 1, left, top, size);
            }
        } else if (state == Status.WAITING) {
            block(canvas, -2, 0, 1, 4, left, top, size);
            block(canvas, -2, 5, 1, 1, left, top, size);
        }
    }

    private static int[][] eye(int state, int frame) {
        switch (state) {
            case Status.SLEEPING: return CLOSED;
            case Status.DONE: return HAPPY;
            case Status.FAILED: return CROSSED;
            // A blink from time to time.
            default: return frame % 12 == 11 ? CLOSED : OPEN;
        }
    }

    private static boolean hole(int[][] eye, int x, int y) {
        for (int[] p : eye) {
            if (y == p[1] && (x == LEFT_EYE + p[0] || x == WIDTH - 1 - LEFT_EYE - p[0])) {
                return true;
            }
        }
        return false;
    }

    static int color(int state) {
        switch (state) {
            case Status.SLEEPING: return GREY;
            case Status.WAITING: return AMBER;
            case Status.FAILED: return RED;
            default: return MINT;
        }
    }

    private void block(Canvas canvas, int x, int y, int width, int height, float left, float top, float size) {
        canvas.drawRect(left + x * size, top + y * size, left + (x + width) * size, top + (y + height) * size, paint);
    }
}
