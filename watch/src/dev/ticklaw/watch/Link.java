package dev.ticklaw.watch;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.bluetooth.BluetoothAdapter;
import android.bluetooth.BluetoothDevice;
import android.bluetooth.BluetoothGatt;
import android.bluetooth.BluetoothGattCharacteristic;
import android.bluetooth.BluetoothGattServer;
import android.bluetooth.BluetoothGattServerCallback;
import android.bluetooth.BluetoothGattService;
import android.bluetooth.BluetoothManager;
import android.bluetooth.BluetoothProfile;
import android.bluetooth.le.AdvertiseCallback;
import android.bluetooth.le.AdvertiseData;
import android.bluetooth.le.AdvertiseSettings;
import android.bluetooth.le.BluetoothLeAdvertiser;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.SharedPreferences;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.ParcelUuid;
import android.os.SystemClock;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.util.Log;
import java.util.UUID;

/** Receives the state from the computer over Bluetooth. In the foreground, or Android stops it. */
public final class Link extends Service {
    static final UUID SERVICE = UUID.fromString("7a1c0001-5d0e-4c7b-9b1a-3f6e2d8c4a10");
    static final UUID STATUS = UUID.fromString("7a1c0002-5d0e-4c7b-9b1a-3f6e2d8c4a10");
    private static final String TAG = "Link";
    private static final String CHANNEL = "link";
    // Short and quick, in milliseconds.
    private static final long TAP = 50;
    private static final long PAUSE = 80;
    private static final long RETRY = 60_000;
    private static final long SILENCE = 4000;
    // Lets the answer to the computer leave before the radio goes off.
    private static final long GOODBYE = 1000;
    /** Set when this app turned Bluetooth off for the night, so it never turns on a radio you turned off. */
    private static final String NAPPING = "napping";

    // Read and written on the main thread only.
    static Status status = Status.NONE;
    /** When the status arrived, on the clock that also counts sleep. */
    static long received;
    static boolean connected;
    /** The signal strength during a test from the computer, or Status.NO_SIGNAL. */
    static int signal = Status.NO_SIGNAL;
    static Runnable listener;

    private final Handler main = new Handler(Looper.getMainLooper());
    private BluetoothManager bluetooth;
    private BluetoothGattServer server;
    private BluetoothLeAdvertiser advertiser;
    private BluetoothDevice computer;
    private SharedPreferences saved;

    private final BroadcastReceiver power = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            int state = intent.getIntExtra(BluetoothAdapter.EXTRA_STATE, BluetoothAdapter.ERROR);
            if (state == BluetoothAdapter.STATE_ON) {
                saved.edit().putBoolean(NAPPING, false).apply();
                open();
            } else if (state == BluetoothAdapter.STATE_TURNING_OFF) {
                close();
            }
        }
    };

    private final BroadcastReceiver awake = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (saved.getBoolean(NAPPING, false)) {
                bluetooth.getAdapter().enable();
            }
        }
    };

    private final Runnable sleep = () -> {
        saved.edit().putBoolean(NAPPING, true).apply();
        if (!bluetooth.getAdapter().disable()) {
            saved.edit().putBoolean(NAPPING, false).apply();
        }
    };

    private final Runnable retry = this::advertise;
    private final Runnable offer = this::offerAgain;

    private final AdvertiseCallback advertising = new AdvertiseCallback() {
        @Override
        public void onStartFailure(int error) {
            Log.w(TAG, "cannot advertise: " + error);
            if (error != ADVERTISE_FAILED_ALREADY_STARTED) {
                advertiser = null;
                main.postDelayed(retry, RETRY);
            }
        }
    };

    private final BluetoothGattServerCallback gatt = new BluetoothGattServerCallback() {
        @Override
        public void onServiceAdded(int result, BluetoothGattService service) {
            main.post(Link.this::advertise);
        }

        @Override
        public void onConnectionStateChange(BluetoothDevice device, int result, int state) {
            main.post(() -> {
                if (state == BluetoothProfile.STATE_CONNECTED && device.getBondState() == BluetoothDevice.BOND_BONDED) {
                    main.removeCallbacks(offer);
                    main.postDelayed(offer, SILENCE);
                } else if (state == BluetoothProfile.STATE_DISCONNECTED) {
                    main.removeCallbacks(offer);
                }
                if (state == BluetoothProfile.STATE_DISCONNECTED && device.equals(computer)) {
                    computer = null;
                    connected = false;
                    show(Status.NONE);
                    advertise();
                }
            });
        }

        @Override
        public void onCharacteristicWriteRequest(BluetoothDevice device, int request,
                BluetoothGattCharacteristic characteristic, boolean prepared, boolean respond, int offset, byte[] value) {
            Status next = prepared || offset != 0 ? null : Status.parse(value);
            boolean night = !prepared && offset == 0 && Status.isGoodNight(value) && device.equals(computer);
            int strength = prepared || offset != 0 || !device.equals(computer) ? Status.NO_SIGNAL : Status.signal(value);
            BluetoothGattServer current = server;
            if (respond && current != null) {
                // Only one byte is sent, so GATT_FAILURE (257) would arrive as 1, "the handle is invalid".
                int result = next == null && !night && strength == Status.NO_SIGNAL ? BluetoothGatt.GATT_REQUEST_NOT_SUPPORTED : BluetoothGatt.GATT_SUCCESS;
                current.sendResponse(device, request, result, 0, null);
            }
            if (night) {
                main.postDelayed(sleep, GOODBYE);
            }
            if (strength != Status.NO_SIGNAL) {
                main.post(() -> showSignal(strength));
            }
            if (next != null) {
                main.post(() -> {
                    main.removeCallbacks(offer);
                    // Other devices can connect too, so only one that sends a valid state stops the announcements.
                    if (!device.equals(computer)) {
                        computer = device;
                        connected = true;
                        stopAdvertising();
                    }
                    show(next);
                    buzz(next.buzzes);
                });
            }
        }
    };

    @Override
    public void onCreate() {
        getSystemService(NotificationManager.class).createNotificationChannel(
                new NotificationChannel(CHANNEL, "Link", NotificationManager.IMPORTANCE_MIN));
        startForeground(1, new Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.stat_sys_data_bluetooth).build());
        bluetooth = getSystemService(BluetoothManager.class);
        saved = getSharedPreferences("link", MODE_PRIVATE);
        registerReceiver(power, new IntentFilter(BluetoothAdapter.ACTION_STATE_CHANGED));
        registerReceiver(awake, new IntentFilter(Intent.ACTION_SCREEN_ON));
        if (bluetooth.getAdapter().isEnabled()) {
            open();
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        return START_STICKY;
    }

    @Override
    public void onDestroy() {
        unregisterReceiver(power);
        unregisterReceiver(awake);
        main.removeCallbacks(sleep);
        close();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void open() {
        if (server != null) {
            return;
        }
        server = bluetooth.openGattServer(this, gatt);
        if (server == null) {
            Log.w(TAG, "cannot open the GATT server");
            return;
        }
        addService();
    }

    private void addService() {
        BluetoothGattService service = new BluetoothGattService(SERVICE, BluetoothGattService.SERVICE_TYPE_PRIMARY);
        // Encrypted, because the project names should not be readable over the air.
        service.addCharacteristic(new BluetoothGattCharacteristic(STATUS,
                BluetoothGattCharacteristic.PROPERTY_WRITE, BluetoothGattCharacteristic.PERMISSION_WRITE_ENCRYPTED));
        server.addService(service);
    }

    /** A paired Mac can remember that the service was gone during an update. Adding it again tells the Mac to look. */
    private void offerAgain() {
        if (server != null && computer == null) {
            server.clearServices();
            addService();
        }
    }

    private void close() {
        main.removeCallbacks(offer);
        stopAdvertising();
        if (server != null) {
            server.close();
            server = null;
        }
        computer = null;
        connected = false;
        show(Status.NONE);
    }

    private void advertise() {
        if (server == null || advertiser != null) {
            return;
        }
        advertiser = bluetooth.getAdapter().getBluetoothLeAdvertiser();
        if (advertiser == null) {
            Log.w(TAG, "this watch cannot advertise");
            return;
        }
        AdvertiseSettings settings = new AdvertiseSettings.Builder()
                .setAdvertiseMode(AdvertiseSettings.ADVERTISE_MODE_LOW_POWER)
                // Reaches the computer from farther away. Only sent while nothing is connected, so it costs little.
                .setTxPowerLevel(AdvertiseSettings.ADVERTISE_TX_POWER_HIGH).setConnectable(true).build();
        advertiser.startAdvertising(settings, new AdvertiseData.Builder().addServiceUuid(new ParcelUuid(SERVICE)).build(), advertising);
    }

    private void stopAdvertising() {
        main.removeCallbacks(retry);
        if (advertiser != null && bluetooth.getAdapter().isEnabled()) {
            advertiser.stopAdvertising(advertising);
        }
        advertiser = null;
    }

    /** Taps once when the link gets close to dropping, so you can feel the edge without looking. */
    private void showSignal(int strength) {
        boolean weak = Status.bars(strength) < 2;
        boolean wasWeak = signal != Status.NO_SIGNAL && Status.bars(signal) < 2;
        if (weak && !wasWeak) {
            buzz(1);
        }
        signal = strength;
        if (listener != null) {
            listener.run();
        }
    }

    private void show(Status next) {
        signal = Status.NO_SIGNAL;
        status = next;
        received = SystemClock.elapsedRealtime();
        if (listener != null) {
            listener.run();
        }
    }

    private void buzz(int times) {
        // Android lets this vibration through in do not disturb mode, so check it here.
        if (times == 0 || getSystemService(NotificationManager.class).getCurrentInterruptionFilter()
                > NotificationManager.INTERRUPTION_FILTER_ALL) {
            return;
        }
        long[] pattern = new long[times * 2];
        for (int i = 0; i < times; i++) {
            pattern[2 * i] = i == 0 ? 0 : PAUSE;
            pattern[2 * i + 1] = TAP;
        }
        getSystemService(Vibrator.class).vibrate(VibrationEffect.createWaveform(pattern, -1));
    }
}
