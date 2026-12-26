#include "wii/udp.h"
namespace wii {
bool Transport::send(const void* bytes, unsigned size, Endpoint to) {
    Phase p = state();
    if ((p != Searching && p != Playing) || !bytes || !size || size > MaxUdp) return false;
    Packet* slot = tx.reserve();
    if (!slot) return false;
    slot->size = size;
    slot->source = to;
    for (unsigned i = 0; i < size; ++i) slot->bytes[i] = ((const unsigned char*)bytes)[i];
    tx.publish();
    return true;
}

bool Transport::handoff(Endpoint opponent) { return handoff(&opponent, 1); }
bool Transport::handoff(const Endpoint* opponents, unsigned count) {
    if (state() != Searching || !count || count > 3) return false;
    for (unsigned i = 0; i < count; ++i) {
        if (!opponents[i].valid() || server.same(opponents[i])) return false;
        for (unsigned j = 0; j < i; ++j) if (opponents[j].same(opponents[i])) return false;
    }
    // No previous peer's prediction may reach a new opponent.
    __atomic_store_n(&earlyReady,0u,__ATOMIC_RELEASE);
    __atomic_store_n(&hintReady,0u,__ATOMIC_RELEASE);
    peer = opponents[0];
    otherCount = count - 1;
    for (unsigned i = 1; i < count; ++i) others[i - 1] = opponents[i];
    while (rx.front()) rx.pop();
    set(Switching);
    return true;
}

const Packet* Transport::receive() {
    Phase p = state();
    if (p != Playing && p != Searching) return nullptr;
    while (Packet* slot = rx.front()) {
        if (p == Playing ? knows(slot->source) : server.same(slot->source)) return slot;
        rx.pop(); // server reply published concurrently with handoff
    }
    return nullptr;
}
}
