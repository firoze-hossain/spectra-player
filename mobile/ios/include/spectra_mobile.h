#ifndef SPECTRA_MOBILE_H
#define SPECTRA_MOBILE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct MobilePlayerHandle MobilePlayerHandle;

/* Lifecycle */
MobilePlayerHandle* spectra_mobile_create(void);
void spectra_mobile_destroy(MobilePlayerHandle* handle);

/* Media & subtitles */
void spectra_mobile_open_path(MobilePlayerHandle* handle, const char* path);
int32_t spectra_mobile_load_subtitle(MobilePlayerHandle* handle, const char* path);

/* Frame rendering & audio output */
void spectra_mobile_render_frame(
    MobilePlayerHandle* handle,
    uint64_t delta_ms,
    int32_t width,
    int32_t height,
    uint32_t* out_argb
);
void spectra_mobile_render_frame_rgba(
    MobilePlayerHandle* handle,
    uint64_t delta_ms,
    int32_t width,
    int32_t height,
    uint8_t* out_rgba
);
void spectra_mobile_pull_audio(
    MobilePlayerHandle* handle,
    float* out_pcm,
    int32_t len
);

/* Transport & playback controls */
void spectra_mobile_play(MobilePlayerHandle* handle);
void spectra_mobile_pause(MobilePlayerHandle* handle);
void spectra_mobile_toggle_play(MobilePlayerHandle* handle);
void spectra_mobile_stop(MobilePlayerHandle* handle);
void spectra_mobile_seek(MobilePlayerHandle* handle, uint64_t target_ms);
void spectra_mobile_seek_relative(MobilePlayerHandle* handle, int64_t delta_ms);
void spectra_mobile_set_volume(MobilePlayerHandle* handle, float volume);
void spectra_mobile_toggle_mute(MobilePlayerHandle* handle);
void spectra_mobile_set_speed(MobilePlayerHandle* handle, float speed);

/* State inspection */
uint64_t spectra_mobile_get_position_ms(MobilePlayerHandle* handle);
uint64_t spectra_mobile_get_duration_ms(MobilePlayerHandle* handle);
int32_t spectra_mobile_get_state(MobilePlayerHandle* handle);

/* Touch & command bridge */
int32_t spectra_mobile_on_touch_down(
    MobilePlayerHandle* handle,
    int32_t x,
    int32_t y,
    int32_t width,
    int32_t height
);
void spectra_mobile_on_touch_move(
    MobilePlayerHandle* handle,
    int32_t x,
    int32_t y,
    int32_t is_down,
    int32_t width,
    int32_t height
);
void spectra_mobile_on_touch_up(MobilePlayerHandle* handle);
void spectra_mobile_on_scroll(MobilePlayerHandle* handle, float delta_y);
int32_t spectra_mobile_poll_command(MobilePlayerHandle* handle);

/* Version */
char* spectra_mobile_version(void);
void spectra_mobile_free_string(char* ptr);

#ifdef __cplusplus
}
#endif

#endif /* SPECTRA_MOBILE_H */
