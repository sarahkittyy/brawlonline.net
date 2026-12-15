/*
BSD 2-Clause License

Copyright (c) 2024-2026, Jamie Meyer

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
*/
#pragma once

#ifdef __cplusplus
extern "C" {
#else
#include <stdbool.h>
#endif

#ifdef _WIN32
#ifdef GEKKONET_STATIC
    // Static library - no import/export needed
#define GEKKONET_API
#else
#ifdef GEKKONET_DLL_EXPORT
    // Building the DLL
#define GEKKONET_API __declspec(dllexport)
#else
    // Using the DLL
#define GEKKONET_API __declspec(dllimport)
#endif
#endif
#else
    // Non-Windows platforms don't need special export macros
#define GEKKONET_API
#endif

// GekkoNet is mostly self contained memory wise using internal memory buffers.
// Technically the user shouldnt need to free or create any memory (look at the examples).
// The only case the user needs to create memory is when slotting in their own GekkoNetAdapter
typedef struct GekkoSession GekkoSession;

typedef enum GekkoSessionType {
    GekkoGameSession, // session for an active player.
    GekkoStressSession, // session to test your local simulation for state desyncs.
    GekkoSpectateSession, // session for spectators watching an active player.
    GekkoReplaySession, // session which plays back a recorded replay.
} GekkoSessionType;

typedef struct GekkoConfig {
    unsigned char num_players;
    unsigned char max_spectators;
    unsigned char input_prediction_window;
    unsigned int spectator_delay;
    unsigned int input_size;
    unsigned int state_size;
    bool limited_saving;
    bool desync_detection;
    unsigned int check_distance;
} GekkoConfig;

typedef enum GekkoPlayerType {
    GekkoLocalPlayer,
    GekkoRemotePlayer,
    GekkoSpectator
} GekkoPlayerType;

typedef struct GekkoNetAddress {
    void* data;
    unsigned int size;
} GekkoNetAddress;

typedef struct GekkoNetResult {
    GekkoNetAddress addr;
    unsigned int data_len;
    void* data;
} GekkoNetResult;

typedef struct GekkoNetAdapter {
    // send data to another peer
    void (*send_data)(GekkoNetAddress* addr, const char* data, int length);
    // receive all packets accumulated between the last frame and now
    // the results within the array will be freed after use using the free_data function
    // the array itself won't be touched
    GekkoNetResult** (*receive_data)(int* length);
    // free data function so gekkonet can cleanup data that the user created.
    void (*free_data)(void* data_ptr);
} GekkoNetAdapter;

typedef enum GekkoGameEventType {
    GekkoEmptyGameEvent = -1,
    GekkoAdvanceEvent,
    GekkoSaveEvent,
    GekkoLoadEvent
} GekkoGameEventType;

typedef struct GekkoGameEvent {
    GekkoGameEventType type;

    union GekkoEventData {
        // events 
        struct GekkoAdvance {
            int frame;
            unsigned int input_len;
            unsigned char* inputs;
            bool rolling_back;
            bool running_ahead;
        } adv;
        struct GekkoSave {
            int frame;
            unsigned int* checksum;
            unsigned int* state_len;
            unsigned char* state;
        } save;
        struct GekkoLoad {
            int frame;
            unsigned int state_len;
            unsigned char* state;
        } load;
    } data;
} GekkoGameEvent;

typedef enum GekkoSessionEventType {
    GekkoEmptySessionEvent = -1,
    GekkoPlayerSyncing,
    GekkoPlayerConnected,
    GekkoPlayerDisconnected,
    GekkoSessionStarted,
    GekkoSpectatorPaused,
    GekkoSpectatorUnpaused,
    GekkoDesyncDetected,
    GekkoReplayFinished
} GekkoSessionEventType;

typedef struct GekkoSessionEvent {
    GekkoSessionEventType type;

    union GekkoSessionData {
        struct GekkoSyncing {
            int handle;
            unsigned char current;
            unsigned char max;
        } syncing;
        struct GekkoConnected {
            int handle;
        } connected;
        struct GekkoDisconnected {
            int handle;
        } disconnected;
        struct GekkoDesynced {
            int frame;
            unsigned int local_checksum;
            unsigned int remote_checksum;
            int remote_handle;
        } desynced;
    } data;
} GekkoSessionEvent;

typedef struct GekkoNetworkStats {
    float kb_sent;
    float kb_received;
    unsigned short last_ping;
    float avg_ping;
    float jitter;
    // the newest of our frames the actor has acked, and the newest frame of the actor's input
    // received (-1: none); the packets the session dropped as malformed, from anyone.
    int acked_frame;
    int received_frame;
    unsigned int dropped_packets;
} GekkoNetworkStats;

// what input suggestions did to the remote players' predictions (gekko_suggestion_stats), summed
// over them since the session started. "the last input" is what a prediction is without them.
typedef struct GekkoSuggestionStats {
    unsigned long long received;     // suggestions taken
    unsigned long long stale;        // dropped: their frame's input had come, or out of range
    unsigned long long changed;      // predictions made with a suggestion other than the last input
    unsigned long long checked;      // predictions checked against the real input
    unsigned long long wrong;        // of them, wrong
    unsigned long long helped;       // of them, right where the last input would have been wrong
    unsigned long long hurt;         // of them, wrong where the last input would have been right
    // frames whose first prediction was wrong: the one the screen showed (a rollback re-runs from
    // its first wrong frame, but a later frame first predicted right was shown right)
    unsigned long long shown_wrong;
    // real inputs a suggestion for their frame made worse than the player's last input (the judge's
    // cost > 0), and players whose suggestions the judge stopped using for the rest of the session
    unsigned long long worse;
    unsigned long long ignored;
} GekkoSuggestionStats;

// how much worse `suggested` was than `previous` (the player's last real input) at predicting `real`,
// the input of the frame the suggestion was for; 0: no worse. Each real input drains a remote
// player's bucket by 1 and adds cost * 200; above 15 * 200 that player's suggestions are not used
// for the rest of the session (Slippi's input suggestions).
typedef unsigned int (*GekkoSuggestionJudge)(const unsigned char* previous,
                                             const unsigned char* suggested,
                                             const unsigned char* real);

// Public Facing API

// creates a session of the given type. the handle has to be empty.
GEKKONET_API bool gekko_create(GekkoSession** session, GekkoSessionType session_type);

// destroys the session and clears the handle.
GEKKONET_API bool gekko_destroy(GekkoSession** session);

// applies the config to the session, call this before adding any actors.
GEKKONET_API void gekko_start(GekkoSession* session, GekkoConfig* config);

// sets the adapter the session sends and receives its packets with.
GEKKONET_API void gekko_net_adapter_set(GekkoSession* session, GekkoNetAdapter* adapter);

// adds a player or spectator and returns its handle, or -1 when it doesnt fit the session.
// remote actors require an address, local ones dont.
GEKKONET_API int gekko_add_actor(GekkoSession* session, GekkoPlayerType player_type, GekkoNetAddress* addr);

// disconnects an actor without destroying the session.
// disconnecting a remote actor drops every actor which shares its address.
// disconnecting a local actor means leaving the session and drops every remote actor and spectator.
GEKKONET_API bool gekko_disconnect_actor(GekkoSession* session, int actor);

// sets the time in ms without received packets before an actor is disconnected automatically.
// a timeout of 0 disables automatic disconnecting. defaults to 5000ms.
GEKKONET_API void gekko_set_disconnect_timeout(GekkoSession* session, unsigned int timeout);

// the input a disconnected player gets after the frame the remaining peers agreed on (zeroes by
// default). input_size bytes; call after gekko_start.
GEKKONET_API void gekko_set_disconnected_input(GekkoSession* session, const void* input);

// the input of a local player for the first frames its delay holds back (zeroes by default); call
// before its first gekko_add_local_input. For a session that continues an earlier one.
GEKKONET_API void gekko_set_local_delay_input(GekkoSession* session, int player, const void* input);

// the session does not advance `frame` or any later frame; rollbacks of earlier frames still run
// (a negative frame removes the limit). For a host that ends a session at an agreed frame.
GEKKONET_API void gekko_set_frame_limit(GekkoSession* session, int frame);

// the newest frame whose inputs from every player are final: no rollback goes back to it or
// earlier (-1 before the session runs or while nothing is confirmed).
GEKKONET_API int gekko_confirmed_frame(GekkoSession* session);

// the frames the next update re-runs for a rollback, from the inputs received so far (0: no
// rollback is pending). The inputs that arrive before that update can only add to them.
GEKKONET_API int gekko_rollback_frames(GekkoSession* session);

// holds a local players input back by the given amount of frames before the
// session uses it, trading input lag for less mispredictions.
GEKKONET_API void gekko_set_local_delay(GekkoSession* session, int player, unsigned char delay);

// simulates the given amount of frames ahead every update and rewinds them
// on the next one, which hides local input delay.
GEKKONET_API void gekko_set_runahead(GekkoSession* session, unsigned char runahead);

// hands the input of a local player to the session, once per player per frame.
GEKKONET_API void gekko_add_local_input(GekkoSession* session, int player, void* input);

// hands the input of a local player to the session for an explicit frame (no delay added): only
// the frame right after the newest local input is taken (false otherwise, and before the first
// gekko_add_local_input). Inputs already taken never change.
GEKKONET_API bool gekko_add_local_input_at(GekkoSession* session, int player, int frame, void* input);

// sends the local inputs added since the last send to the remotes now, without a network poll
// (nothing is received; their frame advantage is recorded at the next poll).
GEKKONET_API void gekko_send_local_inputs(GekkoSession* session);

// sends queued local inputs immediately AND records per-peer frame advantage now (at the
// fractional-delay poll instant, before the remaining wait until simulation). Subsequent acks
// until the next session advance report advantage against the upcoming frame.
GEKKONET_API void gekko_send_local_inputs_and_record_adv(GekkoSession* session);

// the frame of the player's newest local input (-1: none).
GEKKONET_API int gekko_local_input_frame(GekkoSession* session, int player);

// the frame the next update advances.
GEKKONET_API int gekko_current_frame(GekkoSession* session);

// receives what the network has for the session and takes the inputs in it (acks go out with the
// next send); nothing is sent and no frame advantage is recorded.
GEKKONET_API void gekko_receive(GekkoSession* session);

// the input of a remote player for a frame, if it arrived (false: not yet, a prediction stands).
GEKKONET_API bool gekko_received_input(GekkoSession* session, int player, int frame, void* input);

// the frame running now (the last one advanced) had not used the player's input yet when it
// arrived: a misprediction of that frame alone is forgotten (no rollback), as if the frame had run
// with the input. False when an earlier frame of the player is mispredicted too.
GEKKONET_API bool gekko_accept_late_input(GekkoSession* session, int player, int frame);

// input suggestions (Slippi's, after Arte's "subframe rollback"): a remote player's controller as
// its machine saw it after its newest input was taken, its input for `frame` and the frames after
// unless it changes again. `seq` orders a player's suggestions (the highest is the newest). Only
// predictions use them: a frame of that player that has to be predicted gets the newest suggestion
// for it (frame <= that frame, after the player's last input) instead of its last input, and the
// real input is checked against it as before.
GEKKONET_API void gekko_add_input_suggestion(GekkoSession* session, int player, int frame,
                                             unsigned int seq, const void* input);

GEKKONET_API void gekko_suggestion_stats(GekkoSession* session, GekkoSuggestionStats* stats);

// process-wide; nullptr (the default): suggestions are never judged.
GEKKONET_API void gekko_set_suggestion_judge(GekkoSuggestionJudge judge);

// frames added to the local delay in the frame advantage this session reports and records: a
// session that hands its local input over a frame before the update that used to (one frame less
// GekkoNet delay for the same lead, gekko_add_local_input_at) passes 1, so its advantage reads as
// a session without that does (a peer of either kind sees the same).
GEKKONET_API void gekko_set_advantage_delay_bias(GekkoSession* session, int frames);

// advances the session and returns the events the game has to handle in order.
GEKKONET_API GekkoGameEvent** gekko_update_session(GekkoSession* session, int* count);

// returns the events the last update raised, like actors connecting or a replay finishing.
GEKKONET_API GekkoSessionEvent** gekko_session_events(GekkoSession* session, int* count);

// the amount of frames this session runs ahead of its slowest remote player, or when it runs
// ahead of none by more than half a frame, of the remote player furthest ahead (negative).
GEKKONET_API float gekko_frames_ahead(GekkoSession* session);

// copies the network stats gathered for a remote actor or spectator.
GEKKONET_API void gekko_network_stats(GekkoSession* session, int player, GekkoNetworkStats* stats);

// sends and receives packets without advancing the session.
GEKKONET_API void gekko_network_poll(GekkoSession* session);

// starts recording the confirmed inputs of a session. replay sessions cannot record.
// when save_initial_state is set the session stores the gamestate the recording starts at,
// issuing a save event whenever it doesnt hold one already, so playback can start from there.
// the recorded inputs are packed unless disable_compression is set.
GEKKONET_API bool gekko_start_recording(GekkoSession* session, bool save_initial_state, bool disable_compression);

// stops the recording and returns the serialized replay.
// the returned memory is owned by the session and stays valid
// until the session records again or gets destroyed.
GEKKONET_API const unsigned char* gekko_stop_recording(GekkoSession* session, unsigned int* length);

// loads a serialized replay into a replay session.
// the config is stored within the replay so calling gekko_start is not needed.
GEKKONET_API bool gekko_load_replay(GekkoSession* session, const unsigned char* replay_data, unsigned int length);

#ifndef GEKKONET_NO_ASIO

// creates the built in UDP adapter bound to the given port.
// calling this again closes the socket the previous call opened.
GEKKONET_API GekkoNetAdapter* gekko_default_adapter(unsigned short port);

// closes the socket the built in adapter uses.
GEKKONET_API bool gekko_default_adapter_destroy();

#endif // GEKKONET_NO_ASIO

#ifdef __cplusplus  
}
#endif
