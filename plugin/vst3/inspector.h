#pragma once
#include <cstddef>
#include <cstdint>

// A single editor owns a staged working copy. Mutating it has no audio or
// project effects before the explicit controller apply operation.
struct GenesisInspectorRow {
    char label[96], display[96];
    double min, max, step, value;
    std::uint32_t action;
};
extern "C" {
void* genesis_inspector_open(unsigned program, const std::uint8_t* payload, std::size_t size);
void genesis_inspector_close(void* session);
std::size_t genesis_inspector_select(void* session, std::size_t organism, std::size_t section);
std::size_t genesis_inspector_organism(const void* session, std::size_t organism, char* name, std::size_t size);
bool genesis_inspector_info(const void* session, std::size_t index, GenesisInspectorRow* row);
bool genesis_inspector_sample(void* session, std::size_t index, const std::uint8_t* data, std::size_t length);
bool genesis_inspector_set(void* session, std::size_t index, double value);
const std::uint8_t* genesis_inspector_bytes(void* session, std::size_t* size);
}
