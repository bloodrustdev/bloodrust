"""Measure Cargo's external command overhead with release binaries first on PATH."""
import statistics
import subprocess
import time

commands = [["cargo", "bloodrust", "--version"], ["cargo-bloodrust", "--version"]]
samples = [[], []]
differences = []
for block in range(13):
    times = [[], []]
    for index in ([0, 1, 1, 0] if block % 2 else [1, 0, 0, 1]):
        start = time.perf_counter_ns()
        subprocess.run(commands[index], capture_output=True, check=True)
        times[index].append((time.perf_counter_ns() - start) / 1e6)
    if block:
        for index in range(2):
            samples[index].extend(times[index])
        differences.append(statistics.mean(times[0]) - statistics.mean(times[1]))

for command, values in zip(commands, samples):
    print(" ".join(command), "median ms", round(statistics.median(values), 3))
# Order statistics 3 and 10 give 96.14% coverage for 12 independent blocks.
differences.sort()
print("paired median and interval (ms)", statistics.median(differences),
      differences[2], differences[9])
