#pragma once

#include "public.sdk/source/vst/vsteditcontroller.h"
#include <cstddef>
#include <cstdint>

// Main-thread-only view of the validated custom bytes held by the controller.
// Consumers must finish reading the bytes before returning to the host.
struct GenesisProgramData {
    std::uint64_t revision = 0;
    const std::uint8_t* data = nullptr;
    std::size_t size = 0;
};

struct GenesisProgramSource {
    virtual const char* breedingLabel() = 0;
    virtual void breedingAction(bool undo) = 0;
    // Apply a complete, staged patch from the native inspector on the UI thread.
    virtual bool applyInspector(const std::uint8_t* data, std::size_t size) = 0;
    virtual GenesisProgramData currentProgramData() const = 0;

protected:
    ~GenesisProgramSource() = default;
};

inline GenesisProgramData genesisProgramData(Steinberg::Vst::EditController* controller) {
    const auto* source = dynamic_cast<const GenesisProgramSource*>(controller);
    return source ? source->currentProgramData() : GenesisProgramData{};
}

inline bool genesisHasCustomProgram(Steinberg::Vst::EditController* controller) {
    return genesisProgramData(controller).size != 0;
}

struct GenesisGallery {
    virtual const char* candidateInfo() = 0;
    virtual void stepCandidate(int delta) = 0;
protected:
    ~GenesisGallery() = default;
};
