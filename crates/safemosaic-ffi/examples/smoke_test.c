#include "safemosaic.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(condition, message)                                              \
    do {                                                                       \
        if (!(condition)) {                                                    \
            fprintf(stderr, "FAIL (line %d): %s\n", __LINE__, (message));      \
            return 1;                                                          \
        }                                                                      \
    } while (0)

#define IMG_W 240u
#define IMG_H 120u

static size_t pixel_index(uint32_t x, uint32_t y) {
    return ((size_t)y * (size_t)IMG_W + (size_t)x) * 4u;
}

static void fill_rect(uint8_t *buf, int x, int y, int w, int h,
                      uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    int py;
    for (py = y; py < y + h; ++py) {
        int px;
        for (px = x; px < x + w; ++px) {
            size_t i;
            if (px < 0 || py < 0 || px >= (int)IMG_W || py >= (int)IMG_H) {
                continue;
            }
            i = pixel_index((uint32_t)px, (uint32_t)py);
            buf[i + 0] = r;
            buf[i + 1] = g;
            buf[i + 2] = b;
            buf[i + 3] = a;
        }
    }
}

/* Paint blocky fake text strokes on a light field. */
static void draw_fake_text(uint8_t *buf, int x0, int y0, int rw, int rh) {
    int x;
    fill_rect(buf, x0, y0, rw, rh, 246, 247, 250, 255);
    x = x0 + 4;
    while (x + 4 <= x0 + rw - 4) {
        int bar_w = 2 + (x % 3);
        int top = y0 + 4 + (x % 4);
        int bottom = y0 + rh - 4 - (x % 2);
        if (bottom > top) {
            fill_rect(buf, x, top, bar_w, bottom - top, 24, 28, 36, 255);
        }
        x += 7;
    }
}

static int same_pixel(const uint8_t *a, const uint8_t *b, size_t index) {
    return memcmp(a + index, b + index, 4u) == 0;
}

int main(void) {
    const size_t bytes = (size_t)IMG_W * (size_t)IMG_H * 4u;
    uint8_t *buf = (uint8_t *)malloc(bytes);
    uint8_t *snapshot = (uint8_t *)malloc(bytes);
    uint8_t *mask = (uint8_t *)calloc((size_t)IMG_W * (size_t)IMG_H, 1u);
    if (buf == NULL || snapshot == NULL || mask == NULL) {
        fprintf(stderr, "allocation failed\n");
        free(buf);
        free(snapshot);
        free(mask);
        return 1;
    }

    /* 1. Defaults and sanity checks. */
    {
        SafeMosaicConfig cfg = safemosaic_config_default();
        CHECK(cfg.block_size == 12u, "default block_size must be 12");
        CHECK(cfg.mode == SAFEMOSAIC_MODE_ANTI_DEPIX, "default mode must be anti-depix");
        CHECK(cfg.charset == SAFEMOSAIC_CHARSET_MIXED, "default charset must be mixed");
        CHECK(cfg.padding == 2u, "default padding must be 2");
        CHECK(cfg.density >= 0.99f && cfg.density <= 1.01f, "default density must be 1.0");
        CHECK(cfg.has_session_seed == 0u, "default must not carry a session seed");
    }

    SafeMosaicConfig cfg = safemosaic_config_default();
    cfg.block_size = 8u;
    cfg.padding = 2u;
    cfg.has_session_seed = 1u;
    memset(cfg.session_seed, 0x5A, sizeof(cfg.session_seed));

    /* Uniform background across the canvas. */
    fill_rect(buf, 0, 0, (int)IMG_W, (int)IMG_H, 235, 238, 242, 255);

    /* 2. Rectangle path. */
    {
        const int rx = 24;
        const int ry = 16;
        const int rw = 64;
        const int rh = 24;
        int changed_inside = 0;
        int changed_outside = 0;
        int px;
        int py;

        draw_fake_text(buf, rx, ry, rw, rh);
        memcpy(snapshot, buf, bytes);

        CHECK(safemosaic_apply_rect(buf, IMG_W, IMG_H, (uint32_t)rx, (uint32_t)ry,
                                    (uint32_t)rw, (uint32_t)rh, &cfg) == SAFEMOSAIC_OK,
              "safemosaic_apply_rect returned an error");
        CHECK(safemosaic_apply_rect(NULL, IMG_W, IMG_H, 0u, 0u, 8u, 8u, &cfg) < 0,
              "null RGBA pointer must be rejected");

        for (py = 0; py < (int)IMG_H; ++py) {
            for (px = 0; px < (int)IMG_W; ++px) {
                size_t i = pixel_index((uint32_t)px, (uint32_t)py);
                int inside = px >= rx && px < rx + rw && py >= ry && py < ry + rh;
                int inside_padded = px >= rx - (int)cfg.padding &&
                                    px < rx + rw + (int)cfg.padding &&
                                    py >= ry - (int)cfg.padding &&
                                    py < ry + rh + (int)cfg.padding;
                if (!same_pixel(buf, snapshot, i)) {
                    if (inside) {
                        ++changed_inside;
                    }
                    if (!inside_padded) {
                        ++changed_outside;
                    }
                }
            }
        }
        CHECK(changed_inside > 0, "rect region did not change");
        CHECK(changed_outside == 0, "pixels outside the padded rect changed");
        printf("rect path OK: %d pixels changed inside, 0 outside\n", changed_inside);
    }

    /* 3. Brush path. */
    {
        const int fx0 = 34;
        const int fy0 = 70;
        const int frw = 96;
        const int frh = 18;
        const float radius = 11.0f;
        SafeMosaicPoint points[2];
        int changed_inside = 0;
        int changed_outside = 0;
        int px;
        int py;

        fill_rect(buf, 0, 96, (int)IMG_W, 24, 235, 238, 242, 255);
        draw_fake_text(buf, fx0, fy0, frw, frh);
        memcpy(snapshot, buf, bytes);

        points[0].x = 40.0f;
        points[0].y = 79.0f;
        points[1].x = 124.0f;
        points[1].y = 79.0f;
        CHECK(safemosaic_apply_brush(buf, IMG_W, IMG_H, points, 2u, radius, &cfg) ==
                  SAFEMOSAIC_OK,
              "safemosaic_apply_brush returned an error");

        for (py = 0; py < (int)IMG_H; ++py) {
            for (px = 0; px < (int)IMG_W; ++px) {
                size_t i = pixel_index((uint32_t)px, (uint32_t)py);
                float cx = (float)px + 0.5f;
                float cy = (float)py + 0.5f;
                float nearest_x = cx;
                float dx;
                float dy;
                float limit = radius + (float)cfg.padding + 1.0f;
                if (nearest_x < points[0].x) {
                    nearest_x = points[0].x;
                } else if (nearest_x > points[1].x) {
                    nearest_x = points[1].x;
                }
                dx = cx - nearest_x;
                dy = cy - points[0].y;
                if (dx * dx + dy * dy <= limit * limit) {
                    if (!same_pixel(buf, snapshot, i)) {
                        ++changed_inside;
                    }
                } else if (!same_pixel(buf, snapshot, i)) {
                    ++changed_outside;
                }
            }
        }
        CHECK(changed_inside > 0, "brush region did not change");
        CHECK(changed_outside == 0, "pixels outside the padded brush capsule changed");
        printf("brush path OK: %d pixels changed inside, 0 outside\n", changed_inside);
    }

    /* 4. Mask path. */
    {
        const int mx = 150;
        const int my = 20;
        const int mw = 8;
        const int mh = 8;
        int changed_inside = 0;
        int changed_outside = 0;
        int x;
        int y;

        draw_fake_text(buf, mx - 3, my - 3, mw + 6, mh + 6);
        for (y = my; y < my + mh; ++y) {
            for (x = mx; x < mx + mw; ++x) {
                mask[(size_t)y * IMG_W + (size_t)x] = 255u;
            }
        }
        memcpy(snapshot, buf, bytes);

        CHECK(safemosaic_apply_mask(buf, IMG_W, IMG_H, mask, &cfg) == SAFEMOSAIC_OK,
              "safemosaic_apply_mask returned an error");
        for (y = 0; y < (int)IMG_H; ++y) {
            for (x = 0; x < (int)IMG_W; ++x) {
                size_t i = pixel_index((uint32_t)x, (uint32_t)y);
                int inside_mask = x >= mx && x < mx + mw && y >= my && y < my + mh;
                int inside_padded = x >= mx - (int)cfg.padding &&
                                    x < mx + mw + (int)cfg.padding &&
                                    y >= my - (int)cfg.padding &&
                                    y < my + mh + (int)cfg.padding;
                if (!same_pixel(buf, snapshot, i)) {
                    if (inside_mask) {
                        ++changed_inside;
                    }
                    if (!inside_padded) {
                        ++changed_outside;
                    }
                }
            }
        }
        CHECK(changed_inside > 0, "mask region did not change");
        CHECK(changed_outside == 0, "pixels outside the padded mask changed");
        printf("mask path OK: %d pixels changed inside, 0 outside\n", changed_inside);
    }

    free(mask);
    free(snapshot);
    free(buf);
    printf("safemosaic C ABI smoke test passed\n");
    return 0;
}
