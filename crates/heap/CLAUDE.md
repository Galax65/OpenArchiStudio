# openarchistudio-heap

The desktop, command line and Rune install `system()` as the global allocator. The reader's memory meter calls
`allocated()` for the total live bytes. Free physical memory is measured separately by the application.

Workers update individual cache-aligned counters. A block can move between threads, so only the wrapping sum
is meaningful. Publish each lane before its first update. Take active lanes in the same order and retry the
snapshot if the set changed. Keep allocation, logging and callbacks outside the locks.

Use `cargo verify heap_lanes_ open_takes_a_file_as_large` to check the counters and the reader's response to memory pressure.
