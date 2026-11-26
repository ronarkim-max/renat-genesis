// Linux release benchmark for the exported instrument C ABI. Writes raw stereo
// f32 separately from timing so before/after output can be compared with cmp.
#include "../engine.h"
#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <cstdlib>
#include <ctime>
#include <cstring>
#include <fstream>
#include <iostream>
#include <stdexcept>
#include <vector>

namespace {
constexpr int frames = 128;
constexpr double budget = frames * 1e6 / 48000;
using Clock = std::chrono::steady_clock;

double cpuUs() {
    timespec t{};
    if (clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t) != 0) throw std::runtime_error("thread clock");
    return double(t.tv_sec) * 1e6 + double(t.tv_nsec) * .001;
}

void stats(std::vector<double> values) {
    std::sort(values.begin(), values.end());
    for (double q : {.5, .99, .999, 1.0})
        std::cout << '\t' << values.at(static_cast<size_t>(std::ceil(values.size() * q)) - 1);
    std::cout << '\t' << std::count_if(values.begin(), values.end(), [](double us) {return us > budget;});
}

void measure(int program, int notes, bool moves, int blocks, std::ostream& pcm) {
    auto* engine = genesis_create(48000);
    if (!engine) throw std::runtime_error("prepare failed");
    genesis_param(engine, 4, program / 6.0);
    for (int i = 0; i < notes; ++i) genesis_note_id(engine, 45 + 2*i, 100, i);
    std::array<float,frames> left{},right{};
    for (int i=0; i<96; ++i) genesis_render(engine, left.data(), right.data(), frames);
    std::vector<double> wall(blocks), cpu(blocks);
    for (int i=0; i<blocks; ++i) {
        auto begin=Clock::now();
        double thread=cpuUs();
        if (moves && i % 16 == 0) {
            genesis_param(engine, 3, double((i / 16) % 2));
            genesis_param(engine, 4, (i / 16) % 2 ? 1.0 : 0.0);
        }
        genesis_render(engine, left.data(),right.data(), frames);
        cpu[i]=cpuUs()-thread;
        wall[i]=std::chrono::duration<double,std::micro>(Clock::now()-begin).count();
        // The same first two seconds of audio, including every cross-program transition.
        if (i<750) {
            pcm.write(reinterpret_cast<char*>(left.data()),sizeof(left));
            pcm.write(reinterpret_cast<char*>(right.data()),sizeof(right));
        }
    }
    genesis_destroy(engine);
    std::cout<<program<<'\t'<<notes<<'\t'<<moves<<'\t'<<blocks;
    stats(wall); stats(cpu); std::cout<<'\n';
}
}

int main(int argc,char** argv) {
    if (argc!=3) return 2;
    const int blocks=std::atoi(argv[1]);
    if(blocks<1 || blocks>675000) return 2;
    std::ofstream pcm(argv[2],std::ios::binary);
    pcm.exceptions(std::ios::badbit|std::ios::failbit);
    std::cout<<"program\tnotes\ttransition\tblocks\twall_p50_us\twall_p99_us\twall_p999_us\twall_max_us\twall_misses\tcpu_p50_us\tcpu_p99_us\tcpu_p999_us\tcpu_max_us\tcpu_misses\n";
    for(int program:{0,6}) for(int notes:{0,1,8}) measure(program,notes,false,blocks,pcm);
    measure(0,8,true,blocks,pcm);
}
