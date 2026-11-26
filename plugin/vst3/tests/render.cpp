#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivstcomponent.h"
#include "pluginterfaces/vst/ivstprocesscontext.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "public.sdk/source/common/memorystream.h"
#include "public.sdk/source/vst/hosting/eventlist.h"
#include "public.sdk/source/vst/hosting/hostclasses.h"
#include "public.sdk/source/vst/hosting/module.h"
#include "public.sdk/source/vst/hosting/parameterchanges.h"
#include "public.sdk/source/vst/hosting/plugprovider.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <chrono>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <stdexcept>
#include <vector>
#ifdef __linux__
#include <time.h>
#endif

using namespace Steinberg;
using namespace Steinberg::Vst;

namespace {
constexpr int rate = 48000;
constexpr int block = 128;
using Frame = std::array<float, 2>;
using Audio = std::vector<Frame>;

void require(bool condition, const std::string& message) {
    if (!condition) throw std::runtime_error(message);
}

struct Note {
    int frame;
    int key;
    int velocity;
    int id;
};
struct Point {
    int frame;
    ParamID parameter;
    double value;
};
struct Score {
    int length;
    std::vector<Note> notes;
    std::vector<Point> points;
};

// Four bars at 120 BPM. Bass and staggered voicings sustain beneath an
// eighth-note figure. Note IDs pair overlapped voices independently of pitch.
Score score() {
    constexpr int beat = rate / 2;
    constexpr int bar = 4 * beat;
    Score result{4 * bar + rate / 2, {}, {}};
    const int roots[]{38, 34, 41, 36};
    const int voicings[][3]{{53, 57, 64}, {53, 57, 60}, {52, 57, 60}, {52, 55, 62}};
    int id = 0;
    auto add = [&](int start, int length, int key, int velocity) {
        result.notes.push_back({start, key, velocity, id});
        result.notes.push_back({start + length, key, 0, id++});
    };
    for (int section = 0; section < 4; ++section) {
        const auto start = section * bar + 37;
        add(start, 3 * beat + beat / 2, roots[section], 97);
        for (int i = 0; i < 3; ++i) {
            add(start + i * 511, 3 * beat + beat / 4, voicings[section][i], 60 + i * 4);
        }
        for (int i = 0; i < 8; ++i) {
            const auto swing = (i % 2) * 888;
            add(start + i * beat / 2 + swing, beat / 4, voicings[section][i % 3] + 12,
                (i % 3 == 0) ? 88 : 68);
        }
        result.points.push_back({start + beat + 11, 0, 0.25 + section * 0.12});
        result.points.push_back({start + 2 * beat + 91, 1, 0.10 + section * 0.24});
        if (section == 1 || section == 3)
            result.points.push_back({start + 3 * beat + 41, 3, section == 1 ? 0.0 : 1.0});
    }
    std::stable_sort(result.notes.begin(), result.notes.end(),
                     [](const Note& a, const Note& b) { return a.frame < b.frame; });
    return result;
}

// Compare elapsed time with CPU actually consumed by the calling thread.
struct Timing {
    std::vector<double> elapsed;
#ifdef __linux__
    double maxCpu = 0.;
    std::size_t cpuOverBudget = 0;

    static double threadMicros() {
        timespec t{};
        require(clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t) == 0, "read process-thread CPU clock");
        return static_cast<double>(t.tv_sec) * 1e6 + t.tv_nsec / 1e3;
    }
#endif
};

struct Plugin {
    PlugProvider provider;
    IPtr<IComponent> component;
    IPtr<IAudioProcessor> processor;
    IPtr<IEditController> controller;
    bool active = false;
    int32 processMode = kOffline;

    Plugin(const VST3::Hosting::PluginFactory& factory, const VST3::Hosting::ClassInfo& info)
        : provider(factory, info) {
        require(provider.initialize(), "host could not initialize plug-in");
        component = provider.getComponentPtr();
        controller = provider.getControllerPtr();
        processor = U::cast<IAudioProcessor>(component);
        require(component && processor && controller, "missing processor or controller");
    }

    void start(int maxBlock, int32 mode = kOffline) {
        processMode = mode;
        require(component->activateBus(kEvent, kInput, 0, true) == kResultOk, "event bus");
        require(component->activateBus(kAudio, kOutput, 0, true) == kResultOk, "stereo bus");
        ProcessSetup setup{processMode, kSample32, maxBlock, rate};
        require(processor->setupProcessing(setup) == kResultOk, "setupProcessing");
        require(component->setActive(true) == kResultOk, "setActive");
        require(processor->setProcessing(true) == kResultOk, "setProcessing");
        active = true;
    }

    ~Plugin() {
        if (active) {
            processor->setProcessing(false);
            component->setActive(false);
        }
    }

    void restore(MemoryStream& stream) {
        require(stream.seek(0, IBStream::kIBSeekSet, nullptr) == kResultOk, "seek processor state");
        require(component->setState(&stream) == kResultOk, "restore processor state");
        require(stream.seek(0, IBStream::kIBSeekSet, nullptr) == kResultOk, "seek controller state");
        require(controller->setComponentState(&stream) == kResultOk, "restore controller state");
    }

    Audio render(const Score& music, int partition, Timing* timing = nullptr,
                 int64 transportStart = -1) {
        Audio result(music.length);
        std::array<float, 1024> left{}, right{};
        require(partition > 0 && partition <= static_cast<int>(left.size()), "invalid block size");
        float* channels[] = {left.data(), right.data()};
        AudioBusBuffers output{};
        output.numChannels = 2;
        output.channelBuffers32 = channels;
        EventList events;
        ParameterChanges changes(4);
        // The score uses step automation. VST3 continuous queues interpolate
        // between points, so each step needs a held-value anchor one sample
        // before its target (unless the target is the block's first sample).
        std::array<double, 4> prior{};
        for (ParamID id = 0; id < prior.size(); ++id)
            prior[id] = controller->getParamNormalized(id);
        std::size_t n = 0, p = 0;
        for (int start = 0; start < music.length; start += partition) {
            const int size = std::min(partition, music.length - start);
            events.clear();
            changes.clearQueue();
            while (n < music.notes.size() && music.notes[n].frame < start + size) {
                const auto& item = music.notes[n++];
                Event event{};
                event.sampleOffset = item.frame - start;
                event.type = item.velocity ? Event::kNoteOnEvent : Event::kNoteOffEvent;
                if (item.velocity) {
                    event.noteOn.pitch = static_cast<int16>(item.key);
                    event.noteOn.velocity = static_cast<float>(item.velocity) / 127.0f;
                    event.noteOn.noteId = item.id;
                } else {
                    event.noteOff.pitch = static_cast<int16>(item.key);
                    event.noteOff.noteId = item.id;
                }
                require(events.addEvent(event) == kResultOk, "add note");
            }
            while (p < music.points.size() && music.points[p].frame < start + size) {
                const auto& item = music.points[p++];
                int32 index{};
                auto* queue = changes.addParameterData(item.parameter, index);
                require(queue != nullptr, "create automation queue");
                const int offset = item.frame - start;
                if (item.parameter < 3 && offset > 0)
                    require(queue->addPoint(offset - 1, prior[item.parameter], index) == kResultOk,
                            "add step anchor");
                require(queue->addPoint(offset, item.value, index) == kResultOk, "add automation point");
                if (item.parameter < prior.size()) prior[item.parameter] = item.value;
            }
            ProcessData data{};
            data.processMode = processMode;
            data.symbolicSampleSize = kSample32;
            data.numSamples = size;
            data.numOutputs = 1;
            data.outputs = &output;
            data.inputEvents = &events;
            data.inputParameterChanges = &changes;
            ProcessContext context{};
            if (transportStart >= 0) {
                context.state = ProcessContext::kPlaying;
                context.sampleRate = rate;
                context.projectTimeSamples = transportStart + start;
                data.processContext = &context;
            }
            output.silenceFlags = 0;
            if (timing) {
#ifdef __linux__
                const double cpuStart = Timing::threadMicros();
#endif
                const auto begin = std::chrono::steady_clock::now();
                const auto status = processor->process(data);
                const auto elapsed = std::chrono::steady_clock::now() - begin;
#ifdef __linux__
                const double cpu = Timing::threadMicros() - cpuStart;
                timing->maxCpu = std::max(timing->maxCpu, cpu);
                if (cpu > 1e6 * size / rate) ++timing->cpuOverBudget;
#endif
                timing->elapsed.push_back(std::chrono::duration<double, std::micro>(elapsed).count());
                require(status == kResultOk, "timed process");
            } else {
                require(processor->process(data) == kResultOk, "process");
            }
            for (int i = 0; i < size; ++i) {
                require(std::isfinite(left[i]) && std::isfinite(right[i]), "non-finite sample");
                result[start + i] = {left[i], right[i]};
            }
        }
        return result;
    }
};

// WAV export is outside the process loop. Preserve any earlier audition.
void writeWave(const std::filesystem::path& path, const Audio& audio) {
    require(!std::filesystem::exists(path), "choose an unused output WAV path");
    std::ofstream out(path, std::ios::binary);
    out.exceptions(std::ios::badbit | std::ios::failbit);
    auto integer = [&](uint32_t value, int bytes) {
        for (int i = 0; i < bytes; ++i) out.put(static_cast<char>((value >> (8 * i)) & 255));
    };
    uint32_t dataSize = static_cast<uint32_t>(audio.size() * 6);
    out.write("RIFF", 4);
    integer(36 + dataSize, 4);
    out.write("WAVEfmt ", 8);
    integer(16, 4);
    integer(1, 2);
    integer(2, 2);
    integer(rate, 4);
    integer(rate * 6, 4);
    integer(6, 2);
    integer(24, 2);
    out.write("data", 4);
    integer(dataSize, 4);
    for (auto frame : audio) {
        for (auto sample : frame) integer(static_cast<int32_t>(std::lround(sample * 8388607.0)), 3);
    }
    out.close();
}

void test(const std::string& bundle, const std::filesystem::path& destination, bool soak) {
    auto host = owned(new HostApplication);
    PluginContextFactory::instance().setPluginContext(host);
    std::string error;
    auto module = VST3::Hosting::Module::create(bundle, error);
    require(module != nullptr, error);
    const auto& factory = module->getFactory();
    factory.setHostContext(host);
    const auto classes = factory.classInfos();
    const auto found = std::find_if(classes.begin(), classes.end(), [](const auto& item) {
        return item.category() == kVstAudioEffectClass;
    });
    require(found != classes.end(), "no audio processor exported");

    // Save a fresh program with non-default controls, through the
    // same processor queues a DAW would use for hardware/UI automation.
    const std::array<double, 4> initial{0.48, 0.69, 0.61, 1.0};
    MemoryStream state;
    const auto music = score();
    Audio original;
    {
        Plugin source(factory, *found);
        source.start(block);
        Score edit{block, {}, {}};
        for (ParamID id = 0; id < initial.size(); ++id)
            edit.points.push_back({7, id, initial[id]});
        source.render(edit, block);
        require(source.component->getState(&state) == kResultOk && state.getSize() > 0, "save state");
        // A host can hand a truncated chunk to a newer plug-in. Fail closed
        // and preserve the prior project, including its artist-edited controls.
        MemoryStream truncated(state.getData(), state.getSize() - 1);
        require(source.component->setState(&truncated) != kResultOk, "truncated state accepted");
        MemoryStream preserved;
        require(source.component->getState(&preserved) == kResultOk &&
                preserved.getSize() == state.getSize() &&
                std::equal(state.getData(), state.getData() + state.getSize(), preserved.getData()),
                "rejected state changed project");
        // A real host mirrors its automation to the controller on the UI
        // thread. Our step encoder reads these values at transport start.
        for (ParamID id = 0; id < initial.size(); ++id)
            require(source.controller->setParamNormalized(id, initial[id]) == kResultOk,
                    "mirror automation in controller");
        require(source.processor->setProcessing(false) == kResultOk, "stop transport");
        require(source.processor->setProcessing(true) == kResultOk, "restart transport");
        original = source.render(music, block);
    }
    auto bounce = [&](const Score& input, int partition) {
        Plugin reopened(factory, *found);
        reopened.restore(state);
        for (ParamID id = 0; id < initial.size(); ++id)
            require(std::abs(reopened.controller->getParamNormalized(id) - initial[id]) < 1e-6,
                    "saved control differs after restore");
        reopened.start(partition);
        return reopened.render(input, partition);
    };

    const Frame silence{};
    const auto full = bounce(music, block);
    require(original == full, "project reopen did not reproduce original performance");
    require(full == bounce(music, 512), "reopened render differed across block partitions");
    require(std::all_of(full.begin(), full.begin() + 37, [&](Frame f) { return f == silence; }),
            "sound before first MIDI event");
    require(std::all_of(full.end() - 1024, full.end(), [&](Frame f) { return f == silence; }),
            "stuck note after release");
    double energy = 0.0, peak = 0.0;
    for (auto frame : full) {
        for (double value : frame) {
            energy += value * value;
            peak = std::max(peak, std::abs(value));
        }
    }
    double rms = std::sqrt(energy / (2 * full.size()));
    require(rms > 0.005 && peak < 1.0, "invalid level for reference program");

    // A/B isolates coupling: same program, notes, blend, output and seed.
    // Exact prefix equality also detects block-early application of automation.
    Score probe{rate / 2, {{0, 57, 102, 9},{23, 64, 96, 11}}, {}};
    const auto baseline = bounce(probe, block);
    constexpr int change = 6071;
    auto compare = [&](ParamID parameter) {
        probe.points = {{change, parameter, 0.0}};
        const auto altered = bounce(probe, block);
        require(std::equal(baseline.begin(), baseline.begin() + change, altered.begin()),
                "automation changed samples before its offset");
        double difference = 0.0;
        for (int i = change; i < probe.length; ++i)
            for (int c = 0; c < 2; ++c) difference += std::pow(altered[i][c] - baseline[i][c], 2);
        difference = std::sqrt(difference / (2 * (probe.length - change)));
        require(difference > 1e-4, "no audible A/B difference for control " + std::to_string(parameter));
        return difference;
    };
    const double couplingDifference = compare(1);
    const double topologyDifference = compare(3);
    Plugin pedal(factory, *found);
    pedal.restore(state);
    auto midiMapping = U::cast<IMidiMapping>(pedal.controller);
    ParamID damper{};
    require(midiMapping && midiMapping->getMidiControllerAssignment(0, 0, 64, damper) == kResultOk,
            "controller lacks sustain pedal mapping");
    pedal.start(block);
    const Score pedalPhrase{rate, {{0, 69, 100, 7}, {3000, 69, 0, 7}},
                            {{2048, damper, 1.0}, {27000, damper, 0.0}}};
    const auto sustained = pedal.render(pedalPhrase, block);
    require(std::any_of(sustained.begin() + 20000, sustained.begin() + 24000,
                        [](Frame f) { return std::abs(f[0]) > 1e-3; }),
            "damper pedal failed to hold the note");
    require(std::all_of(sustained.end() - 1024, sustained.end(), [&](Frame f) { return f == silence; }),
            "damper pedal release left an active note");
    // Exercise the real-time SDK path without an audio driver. Report every
    // block; an overloaded test machine remains visible in the measurements.
    Plugin stress(factory, *found);
    stress.restore(state);
    stress.start(block, kRealtime);
    Score held{4 * rate, {}, {}};
    for (int i = 0; i < 8; ++i) held.notes.push_back({0, 45 + 2 * i, 96, i});
    Timing timing;
    auto& durations = timing.elapsed;
    const int passes = soak ? 450 : 1; // Four seconds of signal per pass.
    durations.reserve(static_cast<size_t>(passes) * held.length / block);
    for (int pass = 0; pass < passes; ++pass) {
        stress.render(held, block, &timing, static_cast<int64>(pass) * held.length);
        held.notes.clear(); // Keep the original eight notes sounding.
    }
    const auto afterSeek = stress.render(Score{block, {}, {}}, block, nullptr, 67);
    require(std::all_of(afterSeek.begin(), afterSeek.end(), [&](Frame f) { return f == silence; }),
            "voices survived backward transport seek");
    std::sort(durations.begin(), durations.end());
    const auto quantile = [&](double rank) {
        return durations[static_cast<std::size_t>(std::ceil(rank * durations.size())) - 1];
    };
    auto misses = std::count_if(durations.begin(), durations.end(),
                                [](double us) { return us > 1e6 * block / rate; });
    std::cout << "SDK kRealtime, eight held notes, 48 kHz/128, " << durations.size()
              << " in-memory blocks: p99 " << quantile(.99) << " us, p99.9 " << quantile(.999)
              << " us, max " << durations.back() << " us, over budget " << misses << '\n';
#ifdef __linux__
    std::cout << "Calling-thread CPU incl. timer overhead: max " << timing.maxCpu
              << " us, over budget " << timing.cpuOverBudget << '\n';
#endif
    writeWave(destination, full);
    std::cout << found->name() << " | " << full.size() << " stereo frames, peak " << peak
              << ", RMS " << rms << ", coupling A/B difference RMS " << couplingDifference
              << ", topology A/B difference RMS " << topologyDifference << ", state " << state.getSize() << " bytes, identical bounces at 128/512 samples\n";
}
}

int main(int argc, char** argv) {
    try {
        const bool soak = argc == 4 && std::string(argv[3]) == "--soak";
        require(argc == 3 || soak, "usage: genesis-host-test BUNDLE NEW_DEMO.wav [--soak]");
        test(argv[1], argv[2], soak);
        return 0;
    } catch (const std::exception& e) {
        std::cerr << "genesis-host-test: " << e.what() << '\n';
        return 1;
    }
}
