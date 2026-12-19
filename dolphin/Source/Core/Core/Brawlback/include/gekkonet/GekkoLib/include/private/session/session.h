#pragma once

#include "gekkonet.h"
#include "gekko_types.h"

// define GekkoSession internally
struct GekkoSession {
    virtual void Init(GekkoConfig* config) = 0;
    virtual void SetLocalDelay(i32 player, u8 delay) {}
    virtual void SetRunahead(u8 runahead) {}
    virtual void SetNetAdapter(GekkoNetAdapter* adapter) {}
    virtual i32 AddActor(GekkoPlayerType type, GekkoNetAddress* addr) { return -1; }
    virtual bool DisconnectActor(i32 actor) { return false; }
    virtual void SetDisconnectTimeout(u32 timeout) {}
    virtual void SetDisconnectedInput(const void* input) {}
    virtual void AddLocalInput(i32 player, void* input) {}
    virtual bool AddLocalInputAt(i32 player, void* input, i32 frame) { return false; }
    virtual void SendLocalInputsNow() {}
    virtual i32 LocalInputFrame(i32 player) { return -1; }
    virtual i32 CurrentFrame() { return -1; }
    virtual void ReceiveOnly() {}
    virtual bool ReceivedInput(i32 player, i32 frame, void* input) { return false; }
    virtual bool AcceptLateInput(i32 player, i32 frame) { return false; }
    virtual void AddInputSuggestion(i32 player, i32 frame, u32 seq, const void* input) {}
    virtual void SuggestionStats(GekkoSuggestionStats* stats) {}
    virtual void SetAdvantageDelayBias(i32 frames) {}
    virtual void SetFrameLimit(i32 frame) {}
    virtual void SetLocalDelayInput(i32 player, const void* input) {}
    virtual i32 ConfirmedFrame() { return -1; }
    virtual i32 RollbackFrames() { return 0; }
    virtual GekkoGameEvent** UpdateSession(i32* count) = 0;
    virtual GekkoGameEvent** UpdateRollbackOnly(i32* count) { *count = 0; return nullptr; }
    virtual GekkoSessionEvent** Events(i32* count) = 0;
    virtual f32 FramesAhead() { return 0.f; }
    virtual void NetworkStats(i32 player, GekkoNetworkStats* stats) {}
    virtual void NetworkPoll() {}
    virtual bool StartRecording(bool save_initial_state, bool disable_compression) { return false; }
    virtual const u8* StopRecording(u32& length) { return nullptr; }
    virtual bool LoadReplay(const u8* replay_data, u32 length) { return false; }
    virtual ~GekkoSession() = default;
};
