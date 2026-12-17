#ifndef SAFEMOSAIC_H
#define SAFEMOSAIC_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Return codes. All exported functions return 0 on success. */
#define SAFEMOSAIC_OK 0
#define SAFEMOSAIC_ERR_NULL_POINTER (-1)
#define SAFEMOSAIC_ERR_INVALID_ARGUMENT (-2)
#define SAFEMOSAIC_ERR_OUT_OF_BOUNDS (-3)
#define SAFEMOSAIC_ERR_PROCESSING (-4)

/* SafeMosaicConfig.mode values */
#define SAFEMOSAIC_MODE_ANTI_DEPIX 0u
#define SAFEMOSAIC_MODE_TRADITIONAL 1u

/* SafeMosaicConfig.charset values */
#define SAFEMOSAIC_CHARSET_MIXED 0u
#define SAFEMOSAIC_CHARSET_ASCII 1u
#define SAFEMOSAIC_CHARSET_CJK 2u
#define SAFEMOSAIC_CHARSET_DIGITS 3u

/*
 * Configuration shared with safemosaic.
 *
 * Layout (56 bytes on conventional ABIs):
 *   uint32_t block_size;       minimum 2, default 12
 *   uint32_t mode;             0 = AntiDepixText, 1 = Traditional
 *   uint32_t charset;          0 = Mixed, 1 = Ascii, 2 = Cjk, 3 = Digits
 *   uint32_t padding;          pixels around the selection, default 2
 *   float    density;          0.3..=2.0, default 1.0
 *   uint8_t  has_session_seed; nonzero to use session_seed
 *   uint8_t  session_seed[32]; deterministic ChaCha20 seed bytes
 */
typedef struct SafeMosaicConfig {
    uint32_t block_size;
    uint32_t mode;
    uint32_t charset;
    uint32_t padding;
    float density;
    uint8_t has_session_seed;
    uint8_t session_seed[32];
} SafeMosaicConfig;

/* A point in floating-point image coordinates. */
typedef struct SafeMosaicPoint {
    float x;
    float y;
} SafeMosaicPoint;

/* Return the default configuration (block_size=12, anti-depix, mixed, padding=2, density=1). */
SafeMosaicConfig safemosaic_config_default(void);

/*
 * Apply safemosaic to rectangle (x, y, rect_w, rect_h) in a tightly packed RGBA8 buffer.
 *
 * rgba must point to width * height * 4 writable bytes. The rectangle must be non-empty and
 * fully inside the image; otherwise SAFEMOSAIC_ERR_OUT_OF_BOUNDS or
 * SAFEMOSAIC_ERR_INVALID_ARGUMENT is returned.
 *
 * Returns 0 (SAFEMOSAIC_OK) on success or a negative SAFEMOSAIC_ERR_* code.
 */
int32_t safemosaic_apply_rect(uint8_t *rgba,
                              uint32_t width,
                              uint32_t height,
                              uint32_t x,
                              uint32_t y,
                              uint32_t rect_w,
                              uint32_t rect_h,
                              const SafeMosaicConfig *config);

/*
 * Apply safemosaic to every pixel whose mask byte is nonzero.
 *
 * mask must point to width * height readable bytes. The mask dimensions are implicitly
 * width x height and must match the RGBA buffer.
 */
int32_t safemosaic_apply_mask(uint8_t *rgba,
                              uint32_t width,
                              uint32_t height,
                              const uint8_t *mask,
                              const SafeMosaicConfig *config);

/*
 * Apply safemosaic along a brush polyline made of connected capsule strokes.
 *
 * points must contain point_count > 0 finite points. radius must be finite and > 0.
 * A single point draws a round dot.
 */
int32_t safemosaic_apply_brush(uint8_t *rgba,
                               uint32_t width,
                               uint32_t height,
                               const SafeMosaicPoint *points,
                               size_t point_count,
                               float radius,
                               const SafeMosaicConfig *config);

#ifdef __cplusplus
}
#endif

#endif /* SAFEMOSAIC_H */
