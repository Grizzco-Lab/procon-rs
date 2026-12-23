// Keeps an NVIDIA GPU in its compute power state (P2, the memory near full clock) while it runs. A game at 60 fps
// loads the card so little that the driver leaves it in P5, its memory at 810 of 10501 MHz, and a scene with much
// ink then takes longer than a frame. A CUDA context at work holds P2 without root or an X display: this one
// fills 64 KiB every 10 ms and sleeps between. console.sh builds it and runs it as unit <NAME>-gpu.
#include <stdio.h>
#include <time.h>

// The driver's own library is enough: no CUDA toolkit, so no cuda.h
int cuInit(unsigned);
int cuDeviceGet(int *, int);
int cuCtxCreate_v2(void **, unsigned, int);
int cuMemAlloc_v2(unsigned long long *, size_t);
int cuMemsetD8_v2(unsigned long long, unsigned char, size_t);
int cuCtxSynchronize(void);

enum { BYTES = 64 * 1024, SCHED_BLOCKING_SYNC = 4 };

int main(void) {
    int error, device;
    void *context;
    unsigned long long memory;
    const struct timespec period = {.tv_nsec = 10 * 1000 * 1000};

    // SCHED_BLOCKING_SYNC: a wait for the GPU sleeps
    if ((error = cuInit(0)) || (error = cuDeviceGet(&device, 0)) || (error = cuCtxCreate_v2(&context, SCHED_BLOCKING_SYNC, device)) ||
        (error = cuMemAlloc_v2(&memory, BYTES))) {
        fprintf(stderr, "gpu-hold: CUDA error %d at start\n", error);
        return 1;
    }
    // The driver frees the context when the process ends, so a signal needs no handler
    while (!(error = cuMemsetD8_v2(memory, 0, BYTES)) && !(error = cuCtxSynchronize())) nanosleep(&period, NULL);
    fprintf(stderr, "gpu-hold: CUDA error %d\n", error);
    return 1;
}
