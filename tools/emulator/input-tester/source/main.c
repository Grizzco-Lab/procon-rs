// Input and picture tester: shows and logs the pad and sixaxis state the guest sees.
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <switch.h>

#define W 1920
#define H 1080
#define BG 0xFF201814u
#define FG 0xFFF0F0F0u
#define ON 0xFF40E060u
#define OFF 0xFF503830u

static u32 *fb;
static u32 stride;

static void rect(int x, int y, int w, int h, u32 c) {
    if (x < 0) { w += x; x = 0; }
    if (y < 0) { h += y; y = 0; }
    if (x + w > W) w = W - x;
    if (y + h > H) h = H - y;
    for (int j = 0; j < h; j++) {
        u32 *row = fb + (y + j) * stride + x;
        for (int i = 0; i < w; i++) row[i] = c;
    }
}

// 5x7 glyphs, a column a byte
static const u8 FONT[][5] = {
    {0x3E,0x51,0x49,0x45,0x3E},{0x00,0x42,0x7F,0x40,0x00},{0x42,0x61,0x51,0x49,0x46},
    {0x21,0x41,0x45,0x4B,0x31},{0x18,0x14,0x12,0x7F,0x10},{0x27,0x45,0x45,0x45,0x39},
    {0x3C,0x4A,0x49,0x49,0x30},{0x01,0x71,0x09,0x05,0x03},{0x36,0x49,0x49,0x49,0x36},
    {0x06,0x49,0x49,0x29,0x1E},
    {0x7E,0x11,0x11,0x11,0x7E},{0x7F,0x49,0x49,0x49,0x36},{0x3E,0x41,0x41,0x41,0x22},
    {0x7F,0x41,0x41,0x22,0x1C},{0x7F,0x49,0x49,0x49,0x41},{0x7F,0x09,0x09,0x09,0x01},
    {0x3E,0x41,0x49,0x49,0x7A},{0x7F,0x08,0x08,0x08,0x7F},{0x00,0x41,0x7F,0x41,0x00},
    {0x20,0x40,0x41,0x3F,0x01},{0x7F,0x08,0x14,0x22,0x41},{0x7F,0x40,0x40,0x40,0x40},
    {0x7F,0x02,0x0C,0x02,0x7F},{0x7F,0x04,0x08,0x10,0x7F},{0x3E,0x41,0x41,0x41,0x3E},
    {0x7F,0x09,0x09,0x09,0x06},{0x3E,0x41,0x51,0x21,0x5E},{0x7F,0x09,0x19,0x29,0x46},
    {0x46,0x49,0x49,0x49,0x31},{0x01,0x01,0x7F,0x01,0x01},{0x3F,0x40,0x40,0x40,0x3F},
    {0x1F,0x20,0x40,0x20,0x1F},{0x3F,0x40,0x38,0x40,0x3F},{0x63,0x14,0x08,0x14,0x63},
    {0x07,0x08,0x70,0x08,0x07},{0x61,0x51,0x49,0x45,0x43},
};

static void text(int x, int y, int s, u32 c, const char *t) {
    for (; *t; t++, x += 6 * s) {
        int g = -1;
        if (*t >= '0' && *t <= '9') g = *t - '0';
        else if (*t >= 'A' && *t <= 'Z') g = *t - 'A' + 10;
        else if (*t >= 'a' && *t <= 'z') g = *t - 'a' + 10;
        else if (*t == '-') { rect(x + s, y + 3 * s, 3 * s, s, c); continue; }
        else if (*t == '.') { rect(x + 2 * s, y + 6 * s, s, s, c); continue; }
        if (g < 0) continue;
        for (int i = 0; i < 5; i++)
            for (int j = 0; j < 7; j++)
                if (FONT[g][i] >> j & 1) rect(x + i * s, y + j * s, s, s, c);
    }
}

typedef struct { const char *name; u64 bit; } Key;
static const Key KEYS[16] = {
    {"A", HidNpadButton_A}, {"B", HidNpadButton_B}, {"X", HidNpadButton_X}, {"Y", HidNpadButton_Y},
    {"L", HidNpadButton_L}, {"R", HidNpadButton_R}, {"ZL", HidNpadButton_ZL}, {"ZR", HidNpadButton_ZR},
    {"UP", HidNpadButton_Up}, {"DOWN", HidNpadButton_Down}, {"LEFT", HidNpadButton_Left}, {"RIGHT", HidNpadButton_Right},
    {"MINUS", HidNpadButton_Minus}, {"PLUS", HidNpadButton_Plus}, {"LS", HidNpadButton_StickL}, {"RS", HidNpadButton_StickR},
};

static void stick(int cx, int cy, HidAnalogStickState s, const char *name) {
    const int r = 130;
    rect(cx - r, cy - r, 2 * r, 2 * r, OFF);
    rect(cx - r, cy, 2 * r, 2, BG);
    rect(cx, cy - r, 2, 2 * r, BG);
    int dx = (int)s.x * r / 32767, dy = (int)s.y * r / 32767;
    rect(cx + dx - 12, cy - dy - 12, 24, 24, ON);
    char line[48];
    snprintf(line, sizeof line, "%s %d %d", name, s.x, s.y);
    text(cx - r, cy + r + 12, 3, FG, line);
}

static void bar(int x, int y, float v, float full, const char *name) {
    const int half = 250;
    rect(x, y, 2 * half, 30, OFF);
    int w = (int)(v / full * half);
    if (w > half) w = half;
    if (w < -half) w = -half;
    if (w >= 0) rect(x + half, y, w, 30, ON);
    else rect(x + half + w, y, -w, 30, ON);
    rect(x + half, y - 2, 2, 34, FG);
    char line[48];
    snprintf(line, sizeof line, "%s %s%d.%03d", name, v < 0 ? "-" : "", abs((int)v), abs((int)(v * 1000)) % 1000);
    text(x + 2 * half + 16, y + 4, 3, FG, line);
}

int main(int argc, char **argv) {
    padConfigureInput(1, HidNpadStyleSet_NpadStandard);
    PadState pad;
    padInitializeDefault(&pad);

    HidSixAxisSensorHandle six[1];
    hidGetSixAxisSensorHandles(six, 1, HidNpadIdType_No1, HidNpadStyleTag_NpadFullKey);
    hidStartSixAxisSensor(six[0]);

    Framebuffer frame;
    framebufferCreate(&frame, nwindowGetDefault(), W, H, PIXEL_FORMAT_RGBA_8888, 2);
    framebufferMakeLinear(&frame);

    svcOutputDebugString("TESTER START", 12);

    u64 count = 0, last_log = 0;
    u64 last_buttons = ~0ull;
    HidAnalogStickState last_l = {0}, last_r = {0};
    float last_g[3] = {0}, last_a[3] = {0};

    while (appletMainLoop()) {
        padUpdate(&pad);
        u64 buttons = padGetButtons(&pad);
        HidAnalogStickState l = padGetStickPos(&pad, 0), r = padGetStickPos(&pad, 1);
        HidSixAxisSensorState state = {0};
        hidGetSixAxisSensorStates(six[0], &state, 1);

        u32 got_stride;
        fb = framebufferBegin(&frame, &got_stride);
        stride = got_stride / 4;

        rect(0, 0, W, H, BG);
        // Top-left flag: white while any button is held, for timing from the picture
        rect(0, 0, 96, 96, buttons ? 0xFFFFFFFFu : 0xFF000000u);
        // A moving bar shows the picture is live
        int sweep = (int)(count * 8 % (W - 40));
        rect(sweep, 110, 40, 12, 0xFF30A0FFu);

        text(120, 20, 5, FG, "INPUT TESTER");
        char line[64];
        snprintf(line, sizeof line, "FRAME %llu", (unsigned long long)count);
        text(120, 70, 3, FG, line);

        for (int i = 0; i < 16; i++) {
            int x = 100 + (i % 4) * 230, y = 160 + (i / 4) * 110;
            bool on = buttons & KEYS[i].bit;
            rect(x, y, 210, 90, on ? ON : OFF);
            text(x + 12, y + 24, 5, on ? 0xFF000000u : FG, KEYS[i].name);
        }
        stick(320, 780, l, "L");
        stick(800, 780, r, "R");

        const char *names[6] = {"GX", "GY", "GZ", "AX", "AY", "AZ"};
        float v[6] = {state.angular_velocity.x, state.angular_velocity.y, state.angular_velocity.z,
                      state.acceleration.x, state.acceleration.y, state.acceleration.z};
        for (int i = 0; i < 6; i++) bar(1130, 180 + i * 70, v[i], i < 3 ? 2.0f : 1.5f, names[i]);

        framebufferEnd(&frame);

        // One line per change, at most one per 50 ms, unless a button changed
        u64 now = armTicksToNs(armGetSystemTick()) / 1000000;
        bool moved = buttons != last_buttons || abs(l.x - last_l.x) > 200 || abs(l.y - last_l.y) > 200 ||
                     abs(r.x - last_r.x) > 200 || abs(r.y - last_r.y) > 200;
        for (int i = 0; i < 3; i++) {
            if (fabsf(v[i] - last_g[i]) > 0.02f || fabsf(v[i + 3] - last_a[i]) > 0.02f) moved = true;
        }
        if (moved && (buttons != last_buttons || now - last_log >= 50)) {
            char msg[200];
            int n = snprintf(msg, sizeof msg,
                "PAD t=%llu frame=%llu buttons=%llx ls=%d,%d rs=%d,%d gyro=%.3f,%.3f,%.3f accel=%.3f,%.3f,%.3f",
                (unsigned long long)now, (unsigned long long)count, (unsigned long long)buttons, l.x, l.y, r.x, r.y,
                v[0], v[1], v[2], v[3], v[4], v[5]);
            svcOutputDebugString(msg, n);
            last_buttons = buttons; last_l = l; last_r = r;
            for (int i = 0; i < 3; i++) { last_g[i] = v[i]; last_a[i] = v[i + 3]; }
            last_log = now;
        }
        count++;
    }
    framebufferClose(&frame);
    return 0;
}
