#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Creation and destruction run outside the audio callback. The host owns the
// returned instance and serializes all access to it.
void* genesis_create(double sample_rate);
void* genesis_create_patch(double sample_rate, const uint8_t* bytes, size_t len);
typedef struct { uint32_t cell, cost, generation; float centroid; } GenesisMeasurement;
size_t genesis_breed(unsigned program, const uint8_t* bytes, size_t len, uint64_t seed, uint8_t* out, size_t capacity, GenesisMeasurement* measurement);
void genesis_ecology_meters(const void* instance, double* seven_values);
void genesis_destroy(void* instance);
void genesis_note(void* instance, int note, int velocity);
void genesis_note_id(void* instance, int note, int velocity, int note_id);
void genesis_sustain(void* instance, int down);
void genesis_all_off(void* instance);
void genesis_reset(void* instance);
void genesis_resume_notes(void* destination, const void* source);
void genesis_param(void* instance, unsigned id, double normalized);
// Outputs must be writable, non-overlapping arrays of at least count floats.
void genesis_render(void* instance, float* left, float* right, int count);

#ifdef __cplusplus
}
#endif
