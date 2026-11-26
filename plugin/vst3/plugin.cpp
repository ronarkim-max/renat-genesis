#include "editor.h"
#include "engine.h"
#include "pluginterfaces/base/ibstream.h"
#include "pluginterfaces/vst/ivstevents.h"
#include "pluginterfaces/vst/ivstparameterchanges.h"
#include "pluginterfaces/vst/ivstmidicontrollers.h"
#include "pluginterfaces/vst/ivstprocesscontext.h"
#include "public.sdk/source/main/pluginfactory.h"
#include "public.sdk/source/vst/vstaudioeffect.h"
#include "public.sdk/source/vst/vsteditcontroller.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <limits>

namespace Genesis {
using namespace Steinberg;
using namespace Steinberg::Vst;

// Published IDs are also the identities stored in the host project.
const FUID processorID(0x1EA9BDC3, 0xFAFA4074, 0xA1BF3828, 0xC9B8B8B1);
const FUID controllerID(0xC83090C7, 0x53704DE2, 0x983FA760, 0x04B5744A);
constexpr size_t topologyId = 3;
constexpr ParamID allNotesOffId = 0x10000;
constexpr ParamID allSoundsOffId = 0x10001;
constexpr ParamID sustainId = 0x10002;
using Levels = std::array<double, 4>;
constexpr Levels defaults{.40, .32, .75, 0.};
// The restore marker makes a pending UI restore distinct even when its value
// matches the snapshot that the audio thread read before rendering its block.
constexpr std::uint64_t pendingRestore = std::uint64_t(1) << 63;
constexpr std::uint64_t resolution = 1000000;
constexpr std::uint64_t fieldMask = (1u << 20) - 1;

std::uint64_t pack(const Levels& levels) {
    std::uint64_t result = 0;
    for (size_t i = 0; i < topologyId; ++i) {
        const auto value = static_cast<std::uint64_t>(std::llround(levels[i] * resolution));
        result |= value << (20 * i);
    }
    if (levels[topologyId] >= .5) result |= std::uint64_t(1) << 60;
    return result;
}

Levels unpack(std::uint64_t packed) {
    Levels levels{};
    for (size_t i = 0; i < topologyId; ++i)
        levels[i] = double((packed >> (20 * i)) & fieldMask) / resolution;
    levels[topologyId] = double((packed >> 60) & 1);
    return levels;
}

// "RGSI", format 1, embedded two-genome program revision 1, reserved bytes,
// followed by a little-endian 60-bit normalized parameter snapshot and a topology bit.
constexpr std::array<unsigned char, 8> prefix{'R','G','S','I', 1, 1, 0, 0};

bool readState(IBStream* stream, std::uint64_t& result) {
    std::array<unsigned char, 16> bytes{};
    if (!stream) return false;
    for (int32 position = 0; position < 16;) {
        int32 count = 0;
        const auto remaining = 16 - position;
        if (stream->read(bytes.data() + position, remaining, &count) != kResultOk ||
            count <= 0 || count > remaining) return false;
        position += count;
    }
    if (!std::equal(prefix.begin(), prefix.end(), bytes.begin())) return false;
    std::uint64_t packed = 0;
    for (size_t i = 0; i < 8; ++i)
        packed |= std::uint64_t(bytes[8+i]) << (8*i);
    if ((packed >> 61) != 0) return false;
    for (unsigned i = 0; i < 3; ++i)
        if (((packed >> (20*i)) & fieldMask) > resolution) return false;
    result = packed;
    return true;
}

tresult writeState(IBStream* stream, std::uint64_t packed) {
    if (!stream) return kInvalidArgument;
    std::array<unsigned char, 16> bytes{};
    std::copy(prefix.begin(), prefix.end(), bytes.begin());
    for (size_t i = 0; i < 8; ++i)
        bytes[8+i] = static_cast<unsigned char>(packed >> (8*i));
    for (int32 position = 0; position < 16;) {
        int32 count = 0;
        const auto remaining = 16 - position;
        if (stream->write(bytes.data() + position, remaining, &count) != kResultOk ||
            count <= 0 || count > remaining) return kResultFalse;
        position += count;
    }
    return kResultOk;
}

// A VST queue defines line segments, including an implicit point at sample -1.
struct Lane {
    IParamValueQueue* queue = nullptr;
    int32 index = 0, count = 0;
    int32 anchor = -1, next = 0;
    double anchorValue = 0., nextValue = 0.;
    bool ready = false;

    void advance(int32 lastFrame) {
        ready = false;
        while (index < count) {
            int32 frame = 0;
            double value = 0;
            if (queue->getPoint(index++, frame, value) == kResultOk &&
                frame >= 0 && frame >= anchor && frame <= lastFrame && std::isfinite(value)) {
                next = frame;
                nextValue = queue->getParameterId() == topologyId ? double(value >= .5)
                                                       : std::clamp(value, 0., 1.);
                ready = true;
                return;
            }
        }
    }

    double sample(int32 frame, int32 lastFrame, int32& end) {
        while (ready && next <= frame) {
            anchor = next;
            anchorValue = nextValue;
            advance(lastFrame);
        }
        if (!ready) return anchorValue;
        if (queue->getParameterId() == topologyId || nextValue == anchorValue) {
            end = std::min(end, next);
            return anchorValue;
        }
        end = std::min(end, frame + 1);
        const auto fraction = (double(frame) - anchor) / (double(next) - anchor);
        return anchorValue + (nextValue - anchorValue) * fraction;
    }
};

void dispatch(void* engine, const Event& event) {
    if (!engine || event.busIndex != 0) return;
    if (event.type == Event::kNoteOnEvent) {
        const auto& note = event.noteOn;
        if (note.channel != 0 || note.pitch < 0 || note.pitch > 127 ||
            !std::isfinite(note.velocity)) return;
        const auto velocity = std::clamp(note.velocity, 0.f, 1.f);
        const int midiVelocity = velocity == 0.f ? 0 : std::max(1, static_cast<int>(std::lround(127 * velocity)));
        genesis_note_id(engine, note.pitch, midiVelocity, note.noteId);
    } else if (event.type == Event::kNoteOffEvent) {
        if (event.noteOff.channel == 0 && event.noteOff.pitch >= 0 && event.noteOff.pitch <= 127)
            genesis_note_id(engine, event.noteOff.pitch, 0, event.noteOff.noteId);
    }
}

class Processor final : public AudioEffect {
public:
    Processor() {
        setControllerClass(controllerID);
        processContextRequirements.needTransportState();
    }
    ~Processor() override { if (engine) genesis_destroy(engine); }
    static FUnknown* make(void*) { return static_cast<IAudioProcessor*>(new Processor); }

    tresult PLUGIN_API initialize(FUnknown* host) override {
        const auto result = AudioEffect::initialize(host);
        if (result != kResultOk) return result;
        addAudioOutput(STR16("Main"), SpeakerArr::kStereo);
        addEventInput(STR16("Notes"), 1);
        return kResultOk;
    }

    tresult PLUGIN_API setBusArrangements(SpeakerArrangement*, int32 ins,
                                          SpeakerArrangement* outs, int32 count) override {
        return ins == 0 && count == 1 && outs && outs[0] == SpeakerArr::kStereo
            ? kResultTrue : kResultFalse;
    }

    tresult PLUGIN_API setupProcessing(ProcessSetup& setup) override {
        if (!std::isfinite(setup.sampleRate) || setup.sampleRate < 8000 ||
            setup.sampleRate > 384000 || std::trunc(setup.sampleRate) != setup.sampleRate ||
            setup.maxSamplesPerBlock < 0 || setup.symbolicSampleSize != kSample32)
            return kResultFalse;
        return AudioEffect::setupProcessing(setup);
    }

    tresult PLUGIN_API setActive(TBool active) override {
        if (active && !engine) {
            engine = genesis_create(processSetup.sampleRate);
            if (!engine) return kResultFalse;
            resetPlayback();
        } else if (!active && engine) {
            genesis_destroy(engine);
            engine = nullptr;
        }
        return AudioEffect::setActive(active);
    }

    tresult PLUGIN_API setProcessing(TBool state) override {
        if (!state || !processing) resetPlayback();
        processing = state;
        return kResultOk;
    }

    uint32 PLUGIN_API getTailSamples() override {
        // Both embedded genomes have a 240 ms maximum envelope release.
        return static_cast<uint32>(std::ceil(0.24 * processSetup.sampleRate)) + 1;
    }

    tresult PLUGIN_API setState(IBStream* stream) override {
        std::uint64_t packed;
        if (!readState(stream, packed)) return kResultFalse;
        published.store(packed | pendingRestore);
        return kResultOk;
    }

    tresult PLUGIN_API getState(IBStream* stream) override {
        return writeState(stream, published.load() & ~pendingRestore);
    }

    tresult PLUGIN_API process(ProcessData& data) override {
        if (data.numSamples < 0 || data.symbolicSampleSize != kSample32) return kResultFalse;
        if (data.numSamples > 0 && !engine) return kNotInitialized;
        auto snapshot = published.load();
        if (snapshot & pendingRestore) {
            snapshot = published.fetch_and(~pendingRestore) & ~pendingRestore;
            resetPlayback(unpack(snapshot));
        }
        // Continue a live automation curve from the actual previous sample.
        // State serialization's one-ppm rounding only applies on preset recall.
        const auto initial = engine ? applied : unpack(snapshot);
        const int32 lastFrame = std::max(0, data.numSamples - 1);
        std::array<Lane, defaults.size()> lanes{};
        std::array<Lane, 3> midiCommands{};
        for (size_t i = 0; i < lanes.size(); ++i) lanes[i].anchorValue = initial[i];
        if (auto* changes = data.inputParameterChanges) {
            for (int32 i = 0, count = changes->getParameterCount(); i < count; ++i) {
                auto* queue = changes->getParameterData(i);
                if (!queue) continue;
                const auto id = queue->getParameterId();
                if (id >= lanes.size() && (id < allNotesOffId || id > sustainId)) continue;
                auto& lane = id < lanes.size() ? lanes[id] : midiCommands[id - allNotesOffId];
                lane.queue = queue;
                lane.count = queue->getPointCount();
                lane.advance(lastFrame);
            }
        }

        if (data.numSamples > 0) handleTransport(data);
        float* left = nullptr;
        float* right = nullptr;
        if (data.numOutputs > 0 && data.outputs) {
            auto& bus = data.outputs[0];
            if (bus.numChannels == 2 && bus.channelBuffers32) {
                left = bus.channelBuffers32[0];
                right = bus.channelBuffers32[1];
            }
            // No silence indication means the host must inspect the samples.
            bus.silenceFlags = 0;
        }

        Event event{};
        auto* events = data.inputEvents;
        const int32 eventCount = events ? events->getEventCount() : 0;
        int32 eventIndex = 0;
        const auto nextEvent = [&]() {
            while (eventIndex < eventCount) {
                if (events->getEvent(eventIndex++, event) == kResultOk &&
                    event.sampleOffset >= 0 && event.sampleOffset <= lastFrame) return true;
            }
            return false;
        };
        bool hasEvent = nextEvent();
        Levels levels = initial;
        int32 frame = 0;
        do {
            int32 end = data.numSamples;
            for (size_t i = 0; i < lanes.size(); ++i) {
                levels[i] = lanes[i].sample(frame, lastFrame, end);
                if (engine && levels[i] != applied[i]) {
                    genesis_param(engine, static_cast<unsigned>(i), levels[i]);
                    applied[i] = levels[i];
                }
            }
            for (auto& command : midiCommands) {
                while (command.ready && command.next <= frame) {
                    if (engine) {
                        switch (command.queue->getParameterId()) {
                            case allNotesOffId: genesis_all_off(engine); break;
                            case allSoundsOffId: genesis_reset(engine); break;
                            case sustainId: genesis_sustain(engine, command.nextValue >= .5); break;
                        }
                    }
                    command.advance(lastFrame);
                }
                if (command.ready) end = std::min(end, command.next);
            }
            while (hasEvent && event.sampleOffset <= frame) {
                dispatch(engine, event);
                hasEvent = nextEvent();
            }
            if (hasEvent) end = std::min(end, event.sampleOffset);
            if (end > frame) render(left, right, frame, end);
            frame = end;
        } while (frame < data.numSamples);

        const auto result = pack(levels);
        // If the UI restored a state during this block, apply it on the next
        // boundary. An older audio block cannot overwrite that restore.
        if (result != snapshot) published.compare_exchange_strong(snapshot, result);
        return kResultOk;
    }

private:
    static_assert(std::atomic<std::uint64_t>::is_always_lock_free);
    std::atomic<std::uint64_t> published{pack(defaults)};
    Levels applied{};
    void* engine = nullptr;
    bool processing = false;
    bool playing = false;
    int64 nextTransportFrame = 0;

    void resetPlayback() { resetPlayback(unpack(published.load())); }

    void resetPlayback(const Levels& levels) {
        playing = false;
        if (!engine) return;
        applied = levels;
        for (size_t i = 0; i < applied.size(); ++i)
            genesis_param(engine, static_cast<unsigned>(i), applied[i]);
        genesis_reset(engine);
    }

    void handleTransport(const ProcessData& data) {
        const auto* context = data.processContext;
        if (!context) { playing = false; return; }
        const bool running = (context->state & ProcessContext::kPlaying) != 0;
        if (playing && (!running || context->projectTimeSamples != nextTransportFrame))
            resetPlayback();
        playing = running;
        if (context->projectTimeSamples <= std::numeric_limits<int64>::max() - data.numSamples)
            nextTransportFrame = context->projectTimeSamples + data.numSamples;
    }

    void render(float* left, float* right, int32 frame, int32 end) {
        if (left && right && left != right) {
            genesis_render(engine, left + frame, right + frame, end - frame);
            return;
        }
        // Maintain time even when the host disables a bus or aliases both
        // channels. Rust always receives two disjoint writable buffers.
        std::array<float, 128> scratchLeft, scratchRight;
        while (frame < end) {
            const int32 size = std::min<int32>(end - frame, 128);
            genesis_render(engine, scratchLeft.data(), scratchRight.data(), size);
            if (left) std::copy_n(scratchLeft.data(), size, left + frame);
            if (right && left != right) std::copy_n(scratchRight.data(), size, right + frame);
            frame += size;
        }
    }
};

class Controller final : public EditController, public IMidiMapping {
public:
    static FUnknown* make(void*) { return static_cast<IEditController*>(new Controller); }
    tresult PLUGIN_API initialize(FUnknown* host) override {
        const auto result = EditController::initialize(host);
        if (result != kResultOk) return result;
        const TChar* titles[] = {STR16("Species Blend"), STR16("Coupling"), STR16("Output")};
        for (ParamID id = 0; id < topologyId; ++id) {
            auto* parameter = new RangeParameter(titles[id], id, STR16("%"), 0, 100, defaults[id] * 100);
            parameter->setPrecision(1);
            parameters.addParameter(parameter);
        }
        auto* topology = new StringListParameter(STR16("Topology"), topologyId);
        topology->appendString(STR16("Parent"));
        topology->appendString(STR16("Offspring"));
        parameters.addParameter(topology);
        auto* sustain = new StringListParameter(STR16("MIDI Sustain"), sustainId, nullptr,
                                                ParameterInfo::kIsHidden | ParameterInfo::kIsList);
        sustain->appendString(STR16("Off"));
        sustain->appendString(STR16("On"));
        parameters.addParameter(sustain);
        parameters.addParameter(STR16("MIDI All Notes Off"), nullptr, 0, 0, ParameterInfo::kIsHidden, allNotesOffId);
        parameters.addParameter(STR16("MIDI All Sounds Off"), nullptr, 0, 0, ParameterInfo::kIsHidden, allSoundsOffId);
        return kResultOk;
    }

    tresult PLUGIN_API setComponentState(IBStream* stream) override {
        std::uint64_t packed;
        if (!readState(stream, packed)) return kResultFalse;
        const auto levels = unpack(packed);
        for (ParamID id = 0; id < levels.size(); ++id) setParamNormalized(id, levels[id]);
        return kResultOk;
    }

    tresult PLUGIN_API getMidiControllerAssignment(int32 bus, int16 channel, CtrlNumber cc,
                                                  ParamID& id) override {
        if (bus != 0 || channel != 0) return kResultFalse;
        if (cc == kCtrlAllNotesOff) id = allNotesOffId;
        else if (cc == kCtrlAllSoundsOff) id = allSoundsOffId;
        else if (cc == kCtrlSustainOnOff) id = sustainId;
        else return kResultFalse;
        return kResultTrue;
    }

    DEFINE_INTERFACES
        DEF_INTERFACE(IMidiMapping)
    END_DEFINE_INTERFACES(EditController)
    REFCOUNT_METHODS(EditController)

    IPlugView* PLUGIN_API createView(FIDString name) override {
        return name && std::strcmp(name, ViewType::kEditor) == 0 ? createGenesisView(this) : nullptr;
    }
};
}

using namespace Steinberg;
BEGIN_FACTORY_DEF("RENAT", "https://github.com/ronarkim-max/renat-genesis", "")
    DEF_CLASS2(INLINE_UID_FROM_FUID(Genesis::processorID), PClassInfo::kManyInstances,
               kVstAudioEffectClass, "RENAT GENESIS", Vst::kDistributable,
               Vst::PlugType::kInstrumentSynth, "0.2.0", kVstVersionString, Genesis::Processor::make)
    DEF_CLASS2(INLINE_UID_FROM_FUID(Genesis::controllerID), PClassInfo::kManyInstances,
               kVstComponentControllerClass, "RENAT GENESIS Controller", 0,
               "", "0.2.0", kVstVersionString, Genesis::Controller::make)
END_FACTORY
