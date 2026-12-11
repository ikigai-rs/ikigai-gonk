#define _GNU_SOURCE
#include <gnu/libc-version.h>
#include <limits.h>
#include <malloc.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>

enum { THREADS = 64, GROUP = 8, BLOCKS = 512, PINS = 64 };
static pthread_barrier_t phase;
static unsigned wave;
static int done;
static size_t page;

static void *worker(void *arg) {
    uintptr_t id = (uintptr_t)arg;
    void *pins[PINS] = {0};
    // Rotate the hot group across long-lived workers, as different agents become busy.
    for (unsigned round = 0; ; ++round) {
        pthread_barrier_wait(&phase);
        if (done) break;
        void *blocks[BLOCKS];
        int active = id / GROUP == wave % (THREADS / GROUP);
        if (active) {
            for (size_t i = 0; i < BLOCKS; ++i) {
                size_t size = 4096 + ((id * 73 + i * 131 + wave * 37) % 31) * 1024;
                volatile unsigned char *p = malloc(size);
                if (!p) abort();
                blocks[i] = (void *)p;
                for (size_t offset = 0; offset < size; offset += page) p[offset] = 1;
            }
            // Keep a small allocation alive among large temporary allocations. Pins
            // are replaced in a ring, so live bytes do not grow with elapsed time.
            size_t slot = (round / (THREADS / GROUP)) % PINS;
            free(pins[slot]);
            pins[slot] = malloc(2048);
            if (!pins[slot]) abort();
            *(volatile char *)pins[slot] = 1;
        }
        pthread_barrier_wait(&phase);
        if (active) for (size_t i = 0; i < BLOCKS; ++i) free(blocks[i]);
        pthread_barrier_wait(&phase);
    }
    for (size_t i = 0; i < PINS; ++i) free(pins[i]);
    return 0;
}

static long rss_kib(void) {
    FILE *file = fopen("/proc/self/smaps_rollup", "r");
    if (!file) abort();
    char line[256];
    long rss = -1;
    while (fgets(line, sizeof line, file)) {
        if (sscanf(line, "Rss: %ld kB", &rss) == 1) break;
    }
    fclose(file);
    if (rss < 0) abort();
    return rss;
}
static double now(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts)) abort();
    return (double)ts.tv_sec + (double)ts.tv_nsec / 1e9;
}
int main(int argc, char **argv) {
    char *end;
    if (argc != 3) {
        fprintf(stderr, "usage: %s ARENAS SECONDS (0 arenas leaves glibc unchanged)\n", argv[0]);
        return 1;
    }
    long cap = strtol(argv[1], &end, 10);
    if (end == argv[1] || *end || cap < 0 || cap > INT_MAX) return 1;
    long seconds = strtol(argv[2], &end, 10);
    if (end == argv[2] || *end || seconds <= 0) return 1;
    if (cap && !mallopt(M_ARENA_MAX, (int)cap)) abort();
    fprintf(stderr, "glibc=%s cores=%ld cap=%ld workers=%d active=%d\n",
        gnu_get_libc_version(), sysconf(_SC_NPROCESSORS_ONLN), cap, THREADS, GROUP);
    page = (size_t)sysconf(_SC_PAGESIZE);
    pthread_t threads[THREADS];
    if (pthread_barrier_init(&phase, 0, THREADS + 1)) abort();
    for (uintptr_t i = 0; i < THREADS; ++i)
        if (pthread_create(&threads[i], 0, worker, (void *)i)) abort();
    double start = now();
    double next = 0;
    setvbuf(stdout, NULL, _IOLBF, 0);
    printf("seconds,waves,post_burst_rss_kib\n0,0,%ld\n", rss_kib());
    while (now() - start < seconds) {
        pthread_barrier_wait(&phase);
        pthread_barrier_wait(&phase);
        pthread_barrier_wait(&phase);
        ++wave;
        double elapsed = now() - start;
        if (elapsed >= next) {
            printf("%.2f,%u,%ld\n", elapsed, wave, rss_kib());
            next = elapsed + 1;
        }
    }
    printf("%.2f,%u,%ld\n", now() - start, wave, rss_kib());
    done = 1;
    pthread_barrier_wait(&phase);
    for (size_t i = 0; i < THREADS; ++i) pthread_join(threads[i], 0);
}
