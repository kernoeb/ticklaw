package dev.ticklaw.watch;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.os.BatteryManager;
import android.os.Bundle;
import android.os.SystemClock;
import android.provider.Settings;
import android.text.format.DateFormat;
import android.view.View;
import java.util.Date;
import java.util.Locale;

public final class Home extends Activity {
    private static final int LOW_BATTERY = 10;

    private Face face;
    private String datePattern;
    private String time = "";
    private String date = "";
    private String battery = "";
    private boolean low;

    private final BroadcastReceiver tick = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (Intent.ACTION_BATTERY_CHANGED.equals(intent.getAction())) {
                showBattery(intent);
            } else {
                showTime();
            }
        }
    };

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        datePattern = DateFormat.getBestDateTimePattern(Locale.getDefault(), "EEEdMMM");
        face = new Face(this);
        face.setOnClickListener(v -> face.tap());
        face.setOnLongClickListener(v -> {
            startActivity(new Intent(Settings.ACTION_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            return true;
        });
        setContentView(face);
        startForegroundService(new Intent(this, Link.class));
    }

    @Override
    protected void onResume() {
        super.onResume();
        IntentFilter filter = new IntentFilter(Intent.ACTION_TIME_TICK);
        filter.addAction(Intent.ACTION_TIME_CHANGED);
        filter.addAction(Intent.ACTION_TIMEZONE_CHANGED);
        filter.addAction(Intent.ACTION_BATTERY_CHANGED);
        Intent state = registerReceiver(tick, filter);
        if (state != null) {
            showBattery(state);
        }
        showTime();
        Link.listener = face::update;
        face.start();
    }

    @Override
    protected void onPause() {
        unregisterReceiver(tick);
        Link.listener = null;
        face.stop();
        super.onPause();
    }

    // A home screen has nowhere to go back to.
    @Override
    public void onBackPressed() {}

    private void showTime() {
        Date now = new Date();
        time = DateFormat.format(DateFormat.is24HourFormat(this) ? "HH:mm" : "h:mm", now).toString();
        date = DateFormat.format(datePattern, now).toString();
        face.invalidate();
    }

    // Android also sends this event when only the voltage or the temperature changes.
    private void showBattery(Intent state) {
        int level = state.getIntExtra(BatteryManager.EXTRA_LEVEL, 0) * 100 / state.getIntExtra(BatteryManager.EXTRA_SCALE, 100);
        boolean plugged = state.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0;
        String text = level + (plugged ? "% +" : "%");
        if (!text.equals(battery)) {
            battery = text;
            low = level <= LOW_BATTERY;
            face.invalidate();
        }
    }

    private final class Face extends View {
        private static final long TAPPED = 3000;
        private static final int NOT_TAPPED = -1;
        // The computer is out of reach. The same word works in every language.
        private static final String AWAY = "AFK";

        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Typeface thin = Typeface.create("sans-serif-thin", Typeface.NORMAL);
        private final Typeface light = Typeface.create("sans-serif-light", Typeface.NORMAL);
        private final Creature creature = new Creature();
        private final Runnable next = this::advance;
        private final Runnable calm = this::calm;
        private int frame;
        /** The status it has already jumped for, so a tap or a new look does not make it jump again. */
        private Status jumped;
        /** The session shown after a tap. Without any session, a tap only shows the battery. */
        private int tapped = NOT_TAPPED;
        private String label = "";
        private String project = "";

        Face(Context context) {
            super(context);
            paint.setTextAlign(Paint.Align.CENTER);
            paint.setStrokeWidth(2);
        }

        void start() {
            refresh();
        }

        void stop() {
            removeCallbacks(next);
            removeCallbacks(calm);
            tapped = NOT_TAPPED;
        }

        /** The computer sent something new. If the session you look at has moved, go back to the first one. */
        void update() {
            Status.Session[] sessions = Link.status.sessions;
            if (tapped > 0 && (tapped >= sessions.length || !sessions[tapped].project.equals(project))) {
                tapped = 0;
            }
            refresh();
        }

        /** Each tap shows the next session, then the date again. */
        void tap() {
            removeCallbacks(calm);
            jumped = Link.status;
            tapped++;
            if (tapped >= Math.max(1, Link.status.sessions.length)) {
                calm();
                return;
            }
            refresh();
            postDelayed(calm, TAPPED);
        }

        private void calm() {
            tapped = NOT_TAPPED;
            refresh();
        }

        private void refresh() {
            removeCallbacks(next);
            frame = state() == Status.DONE && jumped == Link.status ? Creature.LAST_JUMP : 0;
            Status.Session session = session();
            label = tapped == NOT_TAPPED ? "" : !Link.connected ? AWAY : session == null ? "" : describe(session);
            project = session == null ? "" : session.project;
            invalidate();
            schedule();
        }

        private void schedule() {
            long delay = Creature.delay(state(), frame);
            if (delay > 0) {
                postDelayed(next, delay);
            }
        }

        private void advance() {
            frame++;
            if (state() == Status.DONE && frame >= Creature.LAST_JUMP) {
                jumped = Link.status;
            }
            float u = getWidth() / 100f;
            // Only the mascot moves, so only its area is drawn again.
            invalidate(0, (int) (getHeight() / 2f + 8 * u), getWidth(), (int) (getHeight() / 2f + 28 * u));
            schedule();
        }

        private Status.Session session() {
            Status.Session[] sessions = Link.status.sessions;
            return sessions.length == 0 ? null : sessions[Math.min(Math.max(tapped, 0), sessions.length - 1)];
        }

        private int state() {
            Status.Session session = session();
            return session == null ? Status.SLEEPING : session.state;
        }

        /** The mascot already shows the state, so the text only adds how long Claude has been busy. */
        private String describe(Status.Session session) {
            if (session.busy() && session.minutes == Status.MOST_MINUTES) {
                return session.project + " · 4 h +";
            }
            long minutes = session.minutes + (SystemClock.elapsedRealtime() - Link.received) / 60000;
            if (!session.busy() || minutes == 0) {
                return session.project;
            }
            String spent = minutes < 60 ? minutes + " min" : minutes / 60 + " h " + (minutes % 60 < 10 ? "0" : "") + minutes % 60;
            return session.project + " · " + spent;
        }

        @Override
        protected void onDraw(Canvas canvas) {
            canvas.drawColor(Color.BLACK);
            float u = getWidth() / 100f;
            float x = getWidth() / 2f;
            float y = getHeight() / 2f;
            if (Link.signal != Status.NO_SIGNAL) {
                signal(canvas, x, y, u);
                return;
            }

            line(canvas, time, x, y - 3 * u, 27 * u, thin, 0xFFD0D0D0);
            line(canvas, label.isEmpty() ? date : label, x, y + 6.5f * u, 7 * u, light, 0xFF909090);
            float size = Math.round(1.3f * u);
            creature.draw(canvas, state(), frame, Math.round(x - Creature.WIDTH * size / 2), Math.round(y + 10.5f * u), size);
            if (tapped != NOT_TAPPED || low) {
                line(canvas, battery, x, y + 34 * u, 6 * u, light, 0xFF707070);
            } else {
                dots(canvas, x, y + 32 * u, u);
            }
        }

        /** Bars and the number in dBm, during a signal test from the computer. */
        private void signal(Canvas canvas, float x, float y, float u) {
            int bars = Status.bars(Link.signal);
            int color = bars >= 3 ? 0xFF4CAF50 : bars == 2 ? 0xFFFFB300 : 0xFFE53935;
            line(canvas, Link.signal + " dBm", x, y - 8 * u, 20 * u, thin, 0xFFD0D0D0);
            float width = 6 * u;
            float gap = 3 * u;
            float left = x - 2 * width - 1.5f * gap;
            float bottom = y + 22 * u;
            for (int i = 0; i < 4; i++) {
                paint.setColor(i < bars ? color : 0xFF303030);
                float top = bottom - (i + 1) * 5 * u;
                canvas.drawRect(left + i * (width + gap), top, left + i * (width + gap) + width, bottom, paint);
            }
            line(canvas, battery, x, y + 34 * u, 6 * u, light, 0xFF707070);
        }

        /** One dot for each session, when there are several. A ring is a finished session. */
        private void dots(Canvas canvas, float x, float y, float u) {
            Status.Session[] sessions = Link.status.sessions;
            if (sessions.length < 2) {
                return;
            }
            float gap = 4 * u;
            float left = x - gap * (sessions.length - 1) / 2;
            for (int i = 0; i < sessions.length; i++) {
                boolean done = sessions[i].state == Status.DONE;
                paint.setStyle(done ? Paint.Style.STROKE : Paint.Style.FILL);
                paint.setColor(Creature.color(sessions[i].state));
                canvas.drawCircle(left + i * gap, y, done ? 0.8f * u : u, paint);
            }
            paint.setStyle(Paint.Style.FILL);
        }

        private void line(Canvas canvas, String text, float x, float y, float size, Typeface face, int color) {
            paint.setTypeface(face);
            paint.setTextSize(size);
            // A long project name gets smaller to fit on the round screen.
            float width = paint.measureText(text);
            float room = 0.88f * getWidth();
            if (width > room) {
                paint.setTextSize(size * room / width);
            }
            paint.setColor(color);
            canvas.drawText(text, x, y, paint);
        }
    }
}
