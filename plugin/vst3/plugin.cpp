#include "editor.h"
#include "engine.h"
#include "program_state.h"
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
#include <initializer_list>
#include <limits>
#include <memory>
#include <new>
#include <vector>
#include <thread>
#include <future>
#include <cstdio>
#include "public.sdk/source/common/memorystream.h"

namespace Genesis {
using namespace Steinberg;
using namespace Steinberg::Vst;

// Published IDs are also the identities stored in the host project.
const FUID processorID(0x1EA9BDC3, 0xFAFA4074, 0xA1BF3828, 0xC9B8B8B1);
const FUID controllerID(0xC83090C7, 0x53704DE2, 0x983FA760, 0x04B5744A);
constexpr ParamID topologyId = 3;
constexpr ParamID programId = 4;
constexpr ParamID routeSourceId = 16;
constexpr ParamID routeTargetId = 17;
constexpr ParamID pitchBendId = 20;
constexpr ParamID allNotesOffId = 0x10000;
constexpr ParamID allSoundsOffId = 0x10001;
constexpr ParamID sustainId = 0x10002;

using Levels = std::array<double, 22>;
constexpr Levels defaults{
    .40, .32, .75, 0., 0., .5, .5, .5, .5, .5, .5, .5, .5, .5, .5, .5,
    0., 0., .5, .5, .5, 0.
};

constexpr unsigned steps(ParamID id) {
    if (id == topologyId) return 1;
    if (id == programId) return 6;
    if (id == routeSourceId || id == routeTargetId) return 3;
    return 0;
}

double normalized(ParamID id, double value) {
    const auto count = steps(id);
    value = std::clamp(value, 0., 1.);
    return count ? std::round(value * count) / count : value;
}

using Byte = std::uint8_t;
using Header = std::array<Byte, 8>;
constexpr Header legacyHeader{'R','G','S','I', 1, 1, 0, 0};
constexpr Header currentHeader{'R','G','S','I', 2, 1, defaults.size(), 0};
constexpr size_t payloadBytes = 8 * defaults.size();
constexpr Header embeddedHeader{'R','G','S','I', 3, 0, 1, 0};
constexpr size_t maxPatchBytes = 1024 * 1024;
using Payload = std::vector<Byte>;
static_assert(std::numeric_limits<double>::is_iec559 && sizeof(double) == 8);

std::uint32_t crc32(const Byte* bytes, size_t size) {
    std::uint32_t crc = 0xffffffffu;
    for (size_t i = 0; i < size; ++i) {
        crc ^= bytes[i];
        for (int bit = 0; bit < 8; ++bit)
            crc = (crc >> 1) ^ ((crc & 1) ? 0xedb88320u : 0u);
    }
    return ~crc;
}

std::uint64_t decodeLE(const Byte* bytes, size_t size) {
    std::uint64_t value = 0;
    for (size_t i = 0; i < size; ++i)
        value |= std::uint64_t(bytes[i]) << (8 * i);
    return value;
}

void encodeLE(Byte* bytes, size_t size, std::uint64_t value) {
    for (size_t i = 0; i < size; ++i)
        bytes[i] = static_cast<Byte>(value >> (8 * i));
}

bool readBytes(IBStream* stream, Byte* bytes, int32 size) {
    if (!stream) return false;
    for (int32 position = 0; position < size;) {
        int32 count = 0;
        const auto remaining = size - position;
        if (stream->read(bytes + position, remaining, &count) != kResultOk ||
            count <= 0 || count > remaining) return false;
        position += count;
    }
    return true;
}

// v1 packed three one-ppm levels and the parent/offspring bit into 61 bits.
bool readLegacy(IBStream* stream, Levels& result) {
    std::array<Byte, 8> bytes{};
    if (!readBytes(stream, bytes.data(), bytes.size())) return false;
    const auto packed = decodeLE(bytes.data(), bytes.size());
    if (packed >> 61) return false;
    Levels levels = defaults;
    for (ParamID id = 0; id < topologyId; ++id) {
        const auto value = (packed >> (20 * id)) & 0xfffffu;
        if (value > 1000000) return false;
        levels[id] = double(value) / 1000000.;
    }
    levels[topologyId] = double(packed >> 60);
    result = levels;
    return true;
}

// Decode into temporary values. The caller publishes only after both the
// complete stream and the embedded program have passed validation.
bool readState(IBStream* stream, Levels& result, Payload& payload) {
    Header header{};
    if (!readBytes(stream, header.data(), header.size())) return false;
    if (header == legacyHeader) return readLegacy(stream, result);
    if (header != currentHeader && header != embeddedHeader) return false;

    std::array<Byte, 4> lengthBytes{};
    size_t patchSize = 0;
    size_t parametersOffset = header.size();
    if (header == embeddedHeader) {
        if (!readBytes(stream, lengthBytes.data(), lengthBytes.size())) return false;
        patchSize = static_cast<size_t>(decodeLE(lengthBytes.data(), lengthBytes.size()));
        if (!patchSize || patchSize > maxPatchBytes) return false;
        parametersOffset += lengthBytes.size();
    }
    const size_t patchOffset = parametersOffset + payloadBytes;
    const size_t checksumOffset = patchOffset + patchSize;
    Payload bytes(checksumOffset + 4);
    std::copy(header.begin(), header.end(), bytes.begin());
    if (patchSize) std::copy(lengthBytes.begin(), lengthBytes.end(), bytes.begin() + header.size());
    if (!readBytes(stream, bytes.data() + parametersOffset,
                   static_cast<int32>(bytes.size() - parametersOffset))) return false;
    if (crc32(bytes.data(), checksumOffset) != decodeLE(bytes.data() + checksumOffset, 4))
        return false;
    // The component stream is bounded by the VST state chunk. Reject suffixes
    // outside the declared payload instead of silently omitting them on save.
    Byte extra;
    int32 extraCount = 0;
    stream->read(&extra, 1, &extraCount);
    if (extraCount != 0) return false;
    Levels levels{};
    for (ParamID id = 0; id < levels.size(); ++id) {
        const auto bits = decodeLE(bytes.data() + parametersOffset + 8 * id, 8);
        double value;
        std::memcpy(&value, &bits, sizeof(value));
        if (!std::isfinite(value) || value < 0. || value > 1.) return false;
        if (steps(id) && value != normalized(id, value)) return false;
        levels[id] = value;
    }
    payload.assign(bytes.data() + patchOffset, bytes.data() + checksumOffset);
    result = levels;
    return true;
}

tresult writeState(IBStream* stream, const Levels& levels, const Payload& payload) {
    if (!stream) return kInvalidArgument;
    const auto& header = payload.empty() ? currentHeader : embeddedHeader;
    const size_t parametersOffset = header.size() + (payload.empty() ? 0 : 4);
    const size_t patchOffset = parametersOffset + payloadBytes;
    const size_t checksumOffset = patchOffset + payload.size();
    Payload bytes(checksumOffset + 4);
    std::copy(header.begin(), header.end(), bytes.begin());
    if (!payload.empty()) encodeLE(bytes.data() + header.size(), 4, payload.size());
    for (size_t id = 0; id < levels.size(); ++id) {
        std::uint64_t bits;
        std::memcpy(&bits, &levels[id], sizeof(bits));
        encodeLE(bytes.data() + parametersOffset + 8 * id, 8, bits);
    }
    std::copy(payload.begin(), payload.end(), bytes.data() + patchOffset);
    encodeLE(bytes.data() + checksumOffset, 4, crc32(bytes.data(), checksumOffset));
    for (int32 position = 0; position < static_cast<int32>(bytes.size());) {
        int32 count = 0;
        const auto remaining = static_cast<int32>(bytes.size()) - position;
        if (stream->write(bytes.data() + position, remaining, &count) != kResultOk ||
            count <= 0 || count > remaining) return kResultFalse;
        position += count;
    }
    return kResultOk;
}

void* prepareEngine(double rate, const Payload& payload) {
    return payload.empty() ? genesis_create(rate)
                           : genesis_create_patch(rate, payload.data(), payload.size());
}

// The audio thread publishes its final automation values and the restore
// sequence it actually consumed. Only the UI state writer may retry reads.
struct Snapshot {
    Levels levels = defaults;
    std::uint64_t restore = 0;
};

class PublishedSnapshot {
public:
    PublishedSnapshot() {
        for (size_t i = 0; i < values.size(); ++i) values[i].store(defaults[i]);
    }

    void store(const Snapshot& snapshot) {
        const auto previous = sequence.load(std::memory_order_relaxed);
        sequence.store(previous + 1, std::memory_order_relaxed);
        // A reader that observes any of these fields must also observe the
        // write-in-progress or newer generation on its final sequence read.
        std::atomic_thread_fence(std::memory_order_release);
        for (size_t i = 0; i < values.size(); ++i)
            values[i].store(snapshot.levels[i], std::memory_order_relaxed);
        restore.store(snapshot.restore, std::memory_order_relaxed);
        sequence.store(previous + 2, std::memory_order_release);
    }

    bool tryRead(Snapshot& snapshot) const {
        const auto before = sequence.load(std::memory_order_acquire);
        if (before & 1) return false;
        for (size_t i = 0; i < values.size(); ++i)
            snapshot.levels[i] = values[i].load(std::memory_order_relaxed);
        snapshot.restore = restore.load(std::memory_order_relaxed);
        std::atomic_thread_fence(std::memory_order_acquire);
        return before == sequence.load(std::memory_order_relaxed);
    }

    Snapshot readOnUI() const {
        Snapshot snapshot;
        while (!tryRead(snapshot)) std::this_thread::yield();
        return snapshot;
    }

private:
    static_assert(std::atomic<double>::is_always_lock_free);
    static_assert(std::atomic<std::uint64_t>::is_always_lock_free);
    std::array<std::atomic<double>, defaults.size()> values{};
    std::atomic<std::uint64_t> sequence{0};
    std::atomic<std::uint64_t> restore{0};
};

// The UI owns allocation and destruction. The audio thread transfers
// ownership between the pending slot, active engine and retired list.
struct PreparedRestore {
    Snapshot snapshot;
    void* engine = nullptr;
    PreparedRestore* next = nullptr;
    bool liveAdoption = false;
    ~PreparedRestore() { if (engine) genesis_destroy(engine); }
};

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
                nextValue = normalized(queue->getParameterId(), value);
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
        if (steps(queue->getParameterId()) || nextValue == anchorValue) {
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
    ~Processor() override {
        delete fading;
        delete pending.exchange(nullptr);
        reclaimRetired();
        if (engine) genesis_destroy(engine);
    }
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
        if (active && !isActive) {
            const auto latest = projectLevels();
            auto* prepared = prepareEngine(processSetup.sampleRate, customPayload);
            if (!prepared) return kResultFalse;
            delete pending.exchange(nullptr);
            reclaimRetired();
            engine = prepared;
            isActive = true;
            consumedRestore = requested.restore;
            applied = latest;
            resetPlayback();
        } else if (!active && isActive) {
            delete fading;
            fading = nullptr;
            delete pending.exchange(nullptr);
            reclaimRetired();
            genesis_destroy(engine);
            engine = nullptr;
            isActive = false;
        }
        return AudioEffect::setActive(active);
    }

    tresult PLUGIN_API setProcessing(TBool state) override {
        if (!state || !processing) resetPlayback();
        processing = state;
        return kResultOk;
    }

    uint32 PLUGIN_API getTailSamples() override {
        // An imported graph can contain a 10 s envelope. Include the bounded
        // 3 s FX tail and the short program crossfade in one fixed host budget.
        return static_cast<uint32>(std::ceil(13.1 * processSetup.sampleRate));
    }

    tresult PLUGIN_API notify(IMessage* message) override {
        if (message && message->getMessageID() && std::strcmp(message->getMessageID(),"Genesis.Adopt") == 0) {
            const void* data = nullptr;
            uint32 size = 0;
            if (message->getAttributes()->getBinary("state", data, size) != kResultOk ||
                !data || size > (1u << 20) + 256) return kResultFalse;
            MemoryStream stream(const_cast<void*>(data),size);
            return prepareRestore(&stream, true);
        }
        return AudioEffect::notify(message);
    }

    tresult PLUGIN_API setState(IBStream* stream) override {
        return prepareRestore(stream, false);
    }

    tresult prepareRestore(IBStream* stream, bool live) {
        try {
            reclaimRetired();
            Payload payload;
            auto request = std::make_unique<PreparedRestore>();
            if (!readState(stream, request->snapshot.levels, payload)) return kResultFalse;
            // An inactive custom recall is also compiled and validated before
            // publishing it. Activation will prepare again if the rate changes.
            if (isActive || !payload.empty()) {
                request->engine = prepareEngine(processSetup.sampleRate, payload);
                if (!request->engine) return kResultFalse;
                for (size_t i = 0; i < request->snapshot.levels.size(); ++i)
                    genesis_param(request->engine, static_cast<unsigned>(i), request->snapshot.levels[i]);
                genesis_reset(request->engine);
            }
            request->liveAdoption = live;
            request->snapshot.restore = requested.restore + 1;
            requested = request->snapshot;
            customPayload = std::move(payload);
            delete pending.exchange(request.release());
            return kResultOk;
        } catch (const std::bad_alloc&) {
            return kOutOfMemory;
        }
    }

    tresult PLUGIN_API getState(IBStream* stream) override {
        try {
            reclaimRetired();
            return writeState(stream, projectLevels(), customPayload);
        } catch (const std::bad_alloc&) {
            return kOutOfMemory;
        }
    }

    tresult PLUGIN_API process(ProcessData& data) override {
        if (data.numSamples < 0 || data.symbolicSampleSize != kSample32) return kResultFalse;
        if (data.numSamples > 0 && !engine) return kNotInitialized;
        const auto restored = receiveRestore();
        const auto initial = applied;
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

        if (data.numSamples > 0 && data.outputParameterChanges) {
            meterCountdown -= data.numSamples;
            if (restored || meterCountdown <= 0) {
                meterCountdown = static_cast<int32>(processSetup.sampleRate/20.);
                std::array<double,7> meters{};
                genesis_ecology_meters(engine,meters.data());
                for (unsigned i=0;i<meters.size();++i) {
                    int32 queueIndex=0, pointIndex=0;
                    if (auto* queue=data.outputParameterChanges->addParameterData(96+i,queueIndex))
                        queue->addPoint(lastFrame,meters[i],pointIndex);
                }
            }
        }
        applied = levels;
        if (restored || initial != levels) outgoing.store({levels, consumedRestore});
        return kResultOk;
    }

private:
    // requested, customPayload and isActive belong to UI/lifecycle calls.
    Snapshot requested;
    Payload customPayload;
    bool isActive = false;
    PublishedSnapshot outgoing;
    std::atomic<PreparedRestore*> pending{nullptr}, retired{nullptr};
    static_assert(std::atomic<PreparedRestore*>::is_always_lock_free);
    PreparedRestore* fading = nullptr;
    int32 fadeFrames = 0, fadePosition = 0;
    std::uint64_t consumedRestore = 0;
    Levels applied = defaults;
    void* engine = nullptr;
    bool processing = false;
    bool playing = false;
    int64 nextTransportFrame = 0;
    int32 meterCountdown=0;

    Levels projectLevels() const {
        const auto audio = outgoing.readOnUI();
        return audio.restore == requested.restore ? audio.levels : requested.levels;
    }

    void reclaimRetired() {
        auto* node = retired.exchange(nullptr);
        while (node) {
            auto* next = node->next;
            delete node;
            node = next;
        }
    }

    void retire(PreparedRestore* request) {
        // Only this producer appends; a UI detach can cause at most one retry.
        auto* head = retired.load();
        do { request->next = head; } while (!retired.compare_exchange_strong(head, request));
    }

    bool receiveRestore() {
        // A second adoption waits until the previous crossfade completes. The
        // UI can replace its unconsumed pending request with a newer decision.
        if (fading || !pending.load()) return false;
        auto* request = pending.exchange(nullptr);
        if (!request) return false;
        if (engine) std::swap(engine, request->engine);
        consumedRestore = request->snapshot.restore;
        applied = request->snapshot.levels;
        if (processing && request->liveAdoption && request->engine && engine) {
            genesis_resume_notes(engine, request->engine);
            fading = request;
            fadeFrames = std::max<int32>(1, static_cast<int32>(std::ceil(.008 * processSetup.sampleRate)));
            fadePosition = 0;
        } else {
            playing = false;
            retire(request);
        }
        return true;
    }

    void resetPlayback() {
        if (fading) {
            retire(fading);
            fading = nullptr;
        }
        playing = false;
        if (!engine) return;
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
        // During live adoption, bound work and memory to two prepared engines
        // and one 128-frame workspace. Reclaim only on the non-RT side.
        if (fading) {
            std::array<float, 128> oldLeft, oldRight, newLeft, newRight;
            while (fading && frame < end) {
                const auto size = std::min({end - frame, fadeFrames - fadePosition, int32(128)});
                genesis_render(fading->engine, oldLeft.data(), oldRight.data(), size);
                genesis_render(engine, newLeft.data(), newRight.data(), size);
                for (int32 i = 0; i < size; ++i) {
                    const float phase = static_cast<float>(++fadePosition) / fadeFrames;
                    if (left) left[frame+i] = oldLeft[i] + phase * (newLeft[i] - oldLeft[i]);
                    if (right && right != left) right[frame+i] = oldRight[i] + phase * (newRight[i] - oldRight[i]);
                }
                frame += size;
                if (fadePosition == fadeFrames) {
                    retire(fading);
                    fading = nullptr;
                }
            }
        }
        if (frame == end) return;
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

class Controller final : public EditController, public IMidiMapping, public GenesisProgramSource, public GenesisGallery {
public:
    static FUnknown* make(void*) { return static_cast<IEditController*>(new Controller); }
    tresult PLUGIN_API initialize(FUnknown* host) override {
        const auto result = EditController::initialize(host);
        if (result != kResultOk) return result;
        addRange(0, STR16("Species Blend"));
        addRange(1, STR16("Coupling"));
        addRange(2, STR16("Output"));
        addChoices(topologyId, STR16("Topology"), {STR16("Parent"), STR16("Offspring")});
        programNames = addChoices(programId, STR16("Program"), {
            STR16("Duet"), STR16("Alloy Strike"), STR16("Grain Veil"), STR16("Rift Bass"),
            STR16("Feedback Bloom"), STR16("Prism Lead"), STR16("Tidal Choir")
        });
        addRange(5, STR16("Shape"));
        addRange(6, STR16("Attack"));
        addRange(7, STR16("Decay"));
        addRange(8, STR16("Sustain"));
        addRange(9, STR16("Release"));
        addRange(10, STR16("Cutoff"));
        addRange(11, STR16("Resonance"));
        addRange(12, STR16("Motion Rate"));
        addRange(13, STR16("Motion Depth"));
        addRange(14, STR16("Drive"));
        addRange(15, STR16("Space"));
        addChoices(routeSourceId, STR16("Route Source"), {
            STR16("LFO"), STR16("Velocity"), STR16("Amp Envelope"), STR16("Ecosystem")
        });
        addChoices(routeTargetId, STR16("Route Target"), {
            STR16("Colour"), STR16("Coupling"), STR16("Filter"), STR16("Stereo")
        });
        addRange(18, STR16("Route Amount"), STR16("%"), -100., 100.);
        addRange(19, STR16("Tune"), STR16("st"), -12., 12.);
        addRange(pitchBendId, STR16("Performance Bend"), STR16("st"), -2., 2.);
        addRange(21, STR16("Glide"));
        const TChar* meterTitles[]={STR16("Population"),STR16("Generation"),STR16("Energy 1"),
            STR16("Energy 2"),STR16("Energy 3"),STR16("Energy 4"),STR16("Telemetry active")};
        for (unsigned i=0;i<7;++i)
            parameters.addParameter(meterTitles[i],nullptr,0,0.,ParameterInfo::kIsReadOnly|ParameterInfo::kIsHidden,96+i);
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
        try {
            Levels levels;
            Payload payload;
            if (!readState(stream, levels, payload)) return kResultFalse;
            if (!payload.empty()) {
                auto* validation = prepareEngine(48000., payload);
                if (!validation) return kResultFalse;
                genesis_destroy(validation);
            }
            const bool custom = !payload.empty();
            const bool rename = custom != (editorPayload.size() != 0);
            if (rename && programNames &&
                !programNames->replaceString(1, custom ? STR16("Custom") : STR16("Alloy Strike")))
                return kOutOfMemory;
            if (editorPayload != payload) {
                editorPayload = std::move(payload);
                ++editorRevision;
            }
            if (rename && componentHandler) componentHandler->restartComponent(kParamTitlesChanged);
            for (ParamID id = 0; id < levels.size(); ++id) setParamNormalized(id, levels[id]);
            return kResultOk;
        } catch (const std::bad_alloc&) {
            return kOutOfMemory;
        }
    }

    const char* candidateInfo() override {
        breedingLabel();
        if (candidate.empty() || choices.empty()) return job.valid() ? "Rendering candidates" : "No staged candidates";
        const auto& m=choices[selectedChoice].measurement;
        std::snprintf(galleryText,sizeof(galleryText),"%u / %u   Gen %u   Bin %u   %.0f Hz",
            unsigned(selectedChoice+1), unsigned(choices.size()), m.generation,m.cell,double(m.centroid));
        return galleryText;
    }
    void stepCandidate(int delta) override {
        breedingLabel();
        if (choices.empty() || candidate.empty()) return;
        const auto n=static_cast<int>(choices.size());
        selectedChoice=(static_cast<int>(selectedChoice)+(delta<0?-1:1)+n)%n;
        candidate=choices[selectedChoice].patch;
    }

    const char* breedingLabel() override {
        if (job.valid()) {
            if (job.wait_for(std::chrono::seconds(0)) != std::future_status::ready) return "Searching...";
            try {
                choices=job.get();
                selectedChoice=0;
                candidate=choices.empty()?Payload{}:choices.front().patch;
            } catch (...) { choices.clear(); candidate.clear(); }
            failed = candidate.empty();
        }
        if (sourceRevision != editorRevision || sourceProgram != getParamNormalized(programId)) {
            candidate.clear();
            failed = false;
        }
        if (!candidate.empty()) return "Adopt child";
        if (failed) return "Retry breed";
        return getParamNormalized(programId) > 0. ? "Breed" : "Select species";
    }

    void breedingAction(bool undo) override {
        try {
            breedingLabel();
            if (job.valid()) return;
            if (undo && (!hasUndo || undoRevision != editorRevision)) return;
            Levels levels;
            for (ParamID id = 0; id < levels.size(); ++id)
                levels[id] = normalized(id,getParamNormalized(id));
            if (!undo && candidate.empty()) {
                sourceProgram = levels[programId];
                sourceRevision = editorRevision;
                unsigned index = std::lround(sourceProgram * 6.);
                if (!index) return;
                auto seed = ++sequence;
                job = std::async(std::launch::async,[index, seed, bytes=editorPayload] {
                    std::vector<Choice> cells;
                    for (unsigned trial=0; trial<4; ++trial) {
                        Choice child;
                        child.patch.resize(1u << 20);
                        child.patch.resize(genesis_breed(index,bytes.data(),bytes.size(),
                            seed + trial*0x9e3779b9ULL,child.patch.data(),child.patch.size(),&child.measurement));
                        if (child.patch.empty()) continue;
                        auto stored=std::find_if(cells.begin(),cells.end(),[&](const Choice& e){
                            return e.measurement.cell==child.measurement.cell;
                        });
                        if (stored==cells.end()) cells.push_back(std::move(child));
                        else if (child.measurement.cost<stored->measurement.cost) *stored=std::move(child);
                    }
                    return cells;
                });
                return;
            }
            commitProgram(levels, undo ? undoPayload : candidate, undo ? undoProgram : 1./6., !undo);
        } catch (...) { failed = true; }
    }

    bool applyInspector(const std::uint8_t* data, std::size_t size) override {
        if (!data || size == 0 || size > (1u << 20)) return false;
        try {
            Levels levels;
            for (ParamID id = 0; id < levels.size(); ++id)
                levels[id] = normalized(id, getParamNormalized(id));
            return commitProgram(levels, Payload(data, data + size), 1./6., true);
        } catch (const std::bad_alloc&) { return false; }
    }

    GenesisProgramData currentProgramData() const override {
        return {editorRevision, editorPayload.data(), editorPayload.size()};
    }

    tresult PLUGIN_API getMidiControllerAssignment(int32 bus, int16 channel, CtrlNumber cc,
                                                  ParamID& id) override {
        if (bus != 0 || channel != 0) return kResultFalse;
        if (cc == kCtrlAllNotesOff) id = allNotesOffId;
        else if (cc == kCtrlAllSoundsOff) id = allSoundsOffId;
        else if (cc == kCtrlSustainOnOff) id = sustainId;
        else if (cc == kPitchBend) id = pitchBendId;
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

private:
    bool commitProgram(Levels levels, const Payload& payload, double targetProgram, bool remember) {
        auto previous = editorPayload;
        auto previousProgram = levels[programId];
        levels[programId] = targetProgram;
        MemoryStream stream;
        if (writeState(&stream,levels,payload) != kResultOk) return false;
        auto message = owned(allocateMessage());
        if (!message) return false;
        message->setMessageID("Genesis.Adopt");
        if (message->getAttributes()->setBinary("state",stream.getData(),static_cast<uint32>(stream.getSize())) != kResultOk ||
            sendMessage(message) != kResultOk) return false;
        stream.seek(0,IBStream::kIBSeekSet,nullptr);
        if (setComponentState(&stream) != kResultOk) return false;
        hasUndo = remember;
        undoRevision = editorRevision;
        undoPayload = std::move(previous);
        undoProgram = previousProgram;
        candidate.clear();
        failed = false;
        setDirty(true);
        if (componentHandler) componentHandler->restartComponent(kParamValuesChanged);
        return true;
    }

    StringListParameter* programNames = nullptr; // owned by ParameterContainer
    struct Choice { Payload patch; GenesisMeasurement measurement {}; };
    std::future<std::vector<Choice>> job;
    std::vector<Choice> choices;
    size_t selectedChoice=0;
    char galleryText[96] {};

    Payload candidate, undoPayload;
    double sourceProgram = 0., undoProgram = 0.;
    std::uint64_t sourceRevision = 0, undoRevision = 0, sequence = 41;
    bool failed = false, hasUndo = false;
    Payload editorPayload;
    std::uint64_t editorRevision = 0;

    void addRange(ParamID id, const TChar* title, const TChar* unit = STR16("%"),
                  double low = 0., double high = 100.) {
        auto* parameter = new RangeParameter(title, id, unit, low, high,
                                              low + defaults[id] * (high - low));
        parameter->setPrecision(2);
        parameters.addParameter(parameter);
    }

    StringListParameter* addChoices(ParamID id, const TChar* title, std::initializer_list<const TChar*> options) {
        auto* parameter = new StringListParameter(title, id);
        for (const auto* option : options) parameter->appendString(option);
        parameters.addParameter(parameter);
        return parameter;
    }
};
}

using namespace Steinberg;
BEGIN_FACTORY_DEF("RENAT", "https://github.com/ronarkim-max/renat-genesis", "")
    DEF_CLASS2(INLINE_UID_FROM_FUID(Genesis::processorID), PClassInfo::kManyInstances,
               kVstAudioEffectClass, "RENAT GENESIS", Vst::kDistributable,
               Vst::PlugType::kInstrumentSynth, "0.3.0", kVstVersionString, Genesis::Processor::make)
    DEF_CLASS2(INLINE_UID_FROM_FUID(Genesis::controllerID), PClassInfo::kManyInstances,
               kVstComponentControllerClass, "RENAT GENESIS Controller", 0,
               "", "0.3.0", kVstVersionString, Genesis::Controller::make)
END_FACTORY
