/* Nintendo's GameCube Controller Adapter for the Wii U (WUP-028, 057e:0337), and the adapters that show
 * themselves as one: GameCube controllers on a console without GameCube ports (a Wii U in Wii mode, a Wii mini or a
 * later Wii), over USB.
 *
 * The adapter: a HID device with one interrupt endpoint in (0x81) and one out (0x02). A byte 0x13 out starts it; from
 * then it answers every 8 ms with 37 bytes: 0x21, then 9 for each port: its kind (0x10 a wired controller, 0x20 a
 * WaveBird, 0 none; 0x04 set with the grey plug, the rumble's power, in), two bytes of buttons, the two sticks and the
 * two triggers as the controller sends them. 0x11 and a byte for each port sets the rumble.
 *
 * What a GameCube port does with a controller that comes is done here: its sticks and triggers at rest are its origin,
 * taken off what follows, as the SDK's PADRead does; X, Y and Start held for 3 seconds take a new one. A real adapter's
 * first readings can be far off while nobody touches the stick (RiftWii's notes from a Wii U), so an origin is three
 * readings in a row at rest, near each other, and the port is empty until then.
 *
 * A thread of its own waits on the reads; whoever reads the controllers (gc_pads.h) takes the last
 * state. Port N is controller N where no GameCube controller is in the console's own port N. */

#include <gccore.h>
#include <ogc/lwp_watchdog.h>
#include <ogc/usb.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "gcadapter.h"

#define ADAPTER_VID 0x057e
#define ADAPTER_PID 0x0337
#define EP_IN 0x81
#define EP_OUT 0x02
#define REPORT 37
#define PORT_BYTES 9
#define LOOK_MS 500      /* between looks for one */
#define SLOW_LOOKS 4     /* (an IOS whose device list takes long: a few looks at the start only) */
#define GLITCH_REPORTS 3 /* a port seen empty this short a time (24 ms) keeps its controller's last state */
#define ORIGIN_KEPT_MS 150
#define ORIGIN_READS 3
#define ORIGIN_WAIT_MS 500  /* never at rest this long: held, so the middle */
#define REST_REACH 32       /* a stick at rest is this near the middle */
#define REST_STEP 3         /* and moves no more than this between two reports */
#define REST_TRIGGER 80
#define RECALIBRATE_MS 3000
#define SETTLE_MS 500       /* from an adapter's coming to its start */
#define SILENT_MS 1500      /* no report this long: nothing is in its ports */

void so_log(const char* format, ...) __attribute__((weak));
#define SAY(...)                                                                                     \
    do {                                                                                             \
        if (so_log != NULL) {                                                                        \
            so_log(__VA_ARGS__);                                                                     \
        }                                                                                            \
    } while (0)

typedef struct Port {
    u8 here, empty;
    u8 origin[6], have_origin;
    u8 last[6], steady;
    u64 since, held; /* waiting for an origin since; X, Y and Start held since (0: not) */
    u16 buttons;
    s8 stick[4];
    u8 trigger[2];
    u64 left;
} Port;

static Port s_port[4]; /* (interrupts off to change or copy one) */
static volatile int s_running, s_stop, s_open, s_alive;
static lwp_t s_thread = LWP_THREAD_NULL;
static s32 s_fd = -1;
static int s_left_open;
static u8 s_in[64] ATTRIBUTE_ALIGN(32), s_out[32] ATTRIBUTE_ALIGN(32), s_motor[32] ATTRIBUTE_ALIGN(32);
static volatile u8 s_want[4];
static u8 s_sent[4];
static volatile int s_motor_busy;
static void (*volatile s_listener)(const u8 pad[8]);

static s8 stick(u8 raw, u8 rest)
{
    int v = (int) raw - (int) rest;
    return (s8) (v < -128 ? -128 : v > 127 ? 127 : v);
}

static u8 trigger(u8 raw, u8 rest)
{
    return raw > rest ? (u8) (raw - rest) : 0;
}

/* d: the four sticks' axes and the two triggers. 1 once the port has an origin */
static int take_origin(Port* p, const u8* d, u64 now)
{
    int rests = 1, near = p->steady != 0;
    if (p->since == 0) {
        p->since = now;
        p->steady = 0;
        near = 0;
    }
    for (int i = 0; i < 6; i++) {
        int step = (int) d[i] - (int) p->last[i];
        rests &= i < 4 ? d[i] >= 128 - REST_REACH && d[i] <= 128 + REST_REACH : d[i] <= REST_TRIGGER;
        near &= step >= -REST_STEP && step <= REST_STEP;
        p->last[i] = d[i];
    }
    p->steady = !rests ? 0 : near ? p->steady + 1 : 1;
    if (p->steady >= ORIGIN_READS) {
        memcpy(p->origin, d, 6);
        p->have_origin = 1;
    } else if (diff_msec(p->since, now) >= ORIGIN_WAIT_MS) {
        for (int i = 0; i < 6; i++) {
            p->origin[i] = i < 4 ? 128 : 32;
        }
        p->have_origin = 1;
    }
    return p->have_origin;
}

static u16 buttons_of(const u8* d)
{
    static const u16 first[8] = { PAD_BUTTON_A,    PAD_BUTTON_B,     PAD_BUTTON_X,    PAD_BUTTON_Y,
                                  PAD_BUTTON_LEFT, PAD_BUTTON_RIGHT, PAD_BUTTON_DOWN, PAD_BUTTON_UP };
    static const u16 second[4] = { PAD_BUTTON_START, PAD_TRIGGER_Z, PAD_TRIGGER_R, PAD_TRIGGER_L };
    u16 b = 0;
    for (int i = 0; i < 8; i++) {
        b |= d[1] >> i & 1 ? first[i] : 0;
    }
    for (int i = 0; i < 4; i++) {
        b |= d[2] >> i & 1 ? second[i] : 0;
    }
    return b;
}

static volatile u64 s_heard; /* the last report */

static void take_report(const u8* r)
{
    u64 now = gettime();
    u8 pad[8];
    int listen = 0;
    for (int n = 0; n < 4; n++) {
        const u8* d = r + 1 + n * PORT_BYTES;
        u8 kind = d[0] & 0x30;
        Port* p = &s_port[n];
        int was = p->here;
        u32 level = IRQ_Disable();
        if (kind == 0) {
            if (p->here && ++p->empty > GLITCH_REPORTS) {
                p->here = 0;
                p->left = now;
                s_want[n] = 0;
            }
            p->since = p->held = 0;
        } else {
            if (!p->here && p->have_origin && diff_msec(p->left, now) >= ORIGIN_KEPT_MS) {
                p->have_origin = 0;
            }
        }
        if (kind != 0 && (p->have_origin || take_origin(p, d + 3, now))) {
            p->here = 1;
            p->empty = 0;
            if (!(d[0] & 4)) {
                s_want[n] = 0; /* (no power for it) */
            }
            p->buttons = buttons_of(d);
            if ((p->buttons & (PAD_BUTTON_X | PAD_BUTTON_Y | PAD_BUTTON_START)) != (PAD_BUTTON_X | PAD_BUTTON_Y | PAD_BUTTON_START)) {
                p->held = 0;
            } else if (p->held == 0) {
                p->held = now;
            } else if (diff_msec(p->held, now) >= RECALIBRATE_MS) {
                memcpy(p->origin, d + 3, 6);
                p->held = now;
            }
            for (int i = 0; i < 4; i++) {
                p->stick[i] = stick(d[3 + i], p->origin[i]);
            }
            p->trigger[0] = trigger(d[7], p->origin[4]);
            p->trigger[1] = trigger(d[8], p->origin[5]);
            if (!listen) { /* the first: the local player's */
                listen = 1;
                pad[0] = (u8) (p->buttons >> 8);
                pad[1] = (u8) p->buttons;
                memcpy(pad + 2, p->stick, 4);
                memcpy(pad + 6, p->trigger, 2);
            }
        }
        IRQ_Restore(level);
        if (was != p->here) {
            SAY("adapter: port %d: %s", n + 1,
                !p->here ? "empty" : d[0] & 4 ? "a controller" : "a controller (no rumble: the grey plug is not in)");
        }
    }
    s_heard = now;
    if (listen && s_listener != NULL) {
        s_listener(pad);
    }
}

static void all_empty(void)
{
    u32 level = IRQ_Disable();
    memset(s_port, 0, sizeof(s_port));
    memset((void*) s_want, 0, sizeof(s_want));
    IRQ_Restore(level);
}

static s32 motor_done(s32 result, void* user)
{
    (void) result;
    (void) user;
    s_motor_busy = 0;
    return 0;
}

/* Between two reads; not waited for, so that the next read is asked for in time */
static void send_rumble(void)
{
    u8 want[4];
    if (s_motor_busy) {
        return;
    }
    for (int i = 0; i < 4; i++) {
        want[i] = s_want[i];
    }
    if (memcmp(want, s_sent, 4) == 0) {
        return;
    }
    memset(s_motor, 0, sizeof(s_motor));
    s_motor[0] = 0x11;
    memcpy(s_motor + 1, want, 4);
    memcpy(s_sent, want, 4);
    s_motor_busy = 1;
    if (USB_WriteIntrMsgAsync(s_fd, EP_OUT, 5, s_motor, motor_done, NULL) < 0) {
        s_motor_busy = 0;
    }
}

static volatile int s_asked;

static s32 asked_done(s32 result, void* user)
{
    (void) result;
    (void) user;
    s_asked = 1;
    return 0;
}

static int find_and_open(void)
{
    usb_device_entry list[32];
    static u64 came;
    static s32 which;
    u8 count = 0;
    s32 r;
    if (USB_GetDeviceList(list, 32, USB_CLASS_HID, &count) < 0) {
        return 0;
    }
    for (int i = 0; i < count; i++) {
        if (list[i].vid != ADAPTER_VID || list[i].pid != ADAPTER_PID) {
            continue;
        }
        if (came == 0 || which != list[i].device_id) {
            came = gettime();
            which = list[i].device_id;
        }
        while (diff_msec(came, gettime()) < SETTLE_MS && !s_stop) {
            usleep(20000);
        }
        came = 0;
        if (s_stop) {
            return 0;
        }
        r = USB_OpenDevice(list[i].device_id, ADAPTER_VID, ADAPTER_PID, &s_fd);
        if (r < 0 || s_fd == -1) {
            SAY("adapter: the GameCube adapter could not be opened (%d)", (int) r);
            s_fd = -1;
            continue;
        }
        /* SET_PROTOCOL (reports): some copies of the adapter want it, others refuse it. Not waited for long */
        s_asked = 0;
        if (USB_WriteCtrlMsgAsync(s_fd, 0x21, 0x0B, 1, 0, 0, NULL, asked_done, NULL) >= 0) {
            for (int t = 0; t < 100 && !s_asked; t++) {
                usleep(1000);
            }
        }
        memset(s_out, 0, sizeof(s_out));
        s_out[0] = 0x13;
        r = USB_WriteIntrMsg(s_fd, EP_OUT, 1, s_out);
        if (r < 0) {
            SAY("adapter: the GameCube adapter did not start (%d)", (int) r);
            USB_CloseDevice(&s_fd);
            s_fd = -1;
            continue;
        }
        return 1;
    }
    return 0;
}

static void* adapter_main(void* arg)
{
    int slow = 0, fails = 0;
    (void) arg;
    while (!s_stop) {
        int bad = 0;
        u32 reports = 0;
        u64 began = gettime();
        if (slow >= SLOW_LOOKS) {
            break;
        }
        if (!find_and_open()) {
            slow += diff_msec(began, gettime()) > 50;
            for (int i = 0; i < LOOK_MS / 50 && !s_stop; i++) {
                usleep(50000);
            }
            continue;
        }
        memset(s_sent, 0xFF, sizeof(s_sent)); /* (not known: the first report's turn sends it) */
        s_motor_busy = 0;
        s_open = 1;
        while (!s_stop && bad < 5) {
            s32 n = USB_ReadIntrMsg(s_fd, EP_IN, REPORT, s_in);
            /* (IOS gives the length; one that gives 0 for a whole report: its first byte tells) */
            if (n < 0 || (n != 0 && n < REPORT) || s_in[0] != 0x21) {
                bad++;
                usleep(2000);
                continue;
            }
            bad = 0;
            if (reports++ == 0) {
                SAY("adapter: the GameCube adapter answers");
            }
            take_report(s_in);
            s_in[0] = 0;
            send_rumble();
        }
        s_open = 0;
        all_empty();
        if (s_stop) {
            break;
        }
        SAY("adapter: the GameCube adapter stopped answering, or was unplugged");
        USB_CloseDevice(&s_fd);
        s_fd = -1;
        /* (one that is there and never answers is not asked again every moment) */
        fails = reports == 0 ? fails + 1 : 0;
        usleep(fails > 5 ? 5000000 : 500000);
    }
    s_open = 0;
    s_alive = 0;
    return NULL;
}

void bo_gca_start(void)
{
    if (!s_running) {
        s_stop = 0;
        s_alive = 1;
        s_running = LWP_CreateThread(&s_thread, adapter_main, NULL, NULL, 16 * 1024, 105) == 0;
    }
}

/* Leaving: the motors off, no read left waiting in IOS for the next program to find */
void bo_gca_stop(void)
{
    if (!s_running) {
        return;
    }
    s_stop = 1;
    if (s_open) {
        for (int i = 0; i < 20 && s_motor_busy; i++) {
            usleep(1000);
        }
        memset(s_out, 0, sizeof(s_out));
        s_out[0] = 0x11;
        USB_WriteIntrMsg(s_fd, EP_OUT, 5, s_out);
        for (int i = 0; i < 100 && s_open; i++) { /* (its next report, 8 ms at most, ends the read) */
            usleep(1000);
        }
        if (s_open) {
            USB_ClearHalt(s_fd, EP_IN);
            for (int i = 0; i < 100 && s_open; i++) {
                usleep(1000);
            }
        }
    }
    for (int i = 0; i < 300 && s_alive; i++) { /* (or it was looking for one) */
        usleep(1000);
    }
    if (!s_alive && s_fd != -1) {
        s_fd = -1;
        s_left_open = 1;
    }
    s_running = 0;
}

/* An adapter is being read now */
int bo_gca_open(void)
{
    return s_open;
}

int bo_gca_used(void)
{
    return s_left_open;
}

int bo_gca_read(int chan, u16* buttons, s8 sticks[4], u8 triggers[2])
{
    int here;
    u32 level;
    if (chan < 0 || chan > 3) {
        return 0;
    }
    level = IRQ_Disable();
    here = s_port[chan].here && diff_msec(s_heard, gettime()) < SILENT_MS;
    if (here) {
        *buttons = s_port[chan].buttons;
        memcpy(sticks, s_port[chan].stick, 4);
        memcpy(triggers, s_port[chan].trigger, 2);
    }
    IRQ_Restore(level);
    return here;
}

/* The next report's turn sends it (any context) */
void bo_gca_rumble(int chan, int on)
{
    if (chan >= 0 && chan < 4) {
        s_want[chan] = on != 0;
    }
}

/* Early inputs: each report's first controller, as it comes (this thread) */
void bo_gca_listen(void (*fn)(const u8 pad[8]))
{
    s_listener = fn;
}
