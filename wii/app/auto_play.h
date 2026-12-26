#pragma once

namespace autoplay {
// Only arm on the first verified home screen. A cancelled launch or a
// returned loader must leave the player in control, including after Retry.
struct Countdown {
    unsigned frames = 0;
    bool tick(bool ready, bool input) {
        if(!ready || input) frames=0;
        return frames && --frames==0;
    }
};
}
