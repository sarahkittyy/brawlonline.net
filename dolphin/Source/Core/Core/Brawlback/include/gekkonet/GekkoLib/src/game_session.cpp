#include "session/game_session.h"

#include <algorithm>
#include <cassert>
#include <cstring>

#include "Common/Logging/Log.h"

Gekko::GameSession::GameSession()
{
    _host = nullptr;
    _started = false;
    _last_saved_frame = GameInput::NULL_FRAME - 1;
    _disconnected_input = nullptr;
    _last_sent_healthcheck = GameInput::NULL_FRAME;
    _runahead_start_frame = GameInput::NULL_FRAME;
    _runahead_frames = 0;
    _frame_limit = INT32_MAX;
    _config = GekkoConfig();
}

void Gekko::GameSession::Init(GekkoConfig* config)
{
    _host = nullptr;

    _started = false;

    // get given configs
    std::memcpy(&_config, config, sizeof(GekkoConfig));

    // setup input buffer for the players
    _sync.Init(_config.num_players, _config.input_size);

    // setup message system.
    _msg.Init(_config.num_players, _config.input_size);

    // setup game event system
    _game_events.Init(_config.input_size * _config.num_players);

    // setup state storage
    _storage.Init(_config.input_prediction_window, _config.state_size, _config.limited_saving);

    // setup disconnected input for disconnected player within the session
    _disconnected_input = std::make_unique<u8[]>(_config.input_size);
    std::memset(_disconnected_input.get(), 0, _config.input_size);

    // we only detect desyncs whenever we are not limited saving for now.
    _config.desync_detection = _config.limited_saving ? false : _config.desync_detection;
}

void Gekko::GameSession::SetRunahead(u8 runahead)
{
    _runahead_frames = runahead;
}

void Gekko::GameSession::SetLocalDelay(i32 player, u8 delay)
{
    for (u32 i = 0; i < _msg.locals.size(); i++) {
        if (_msg.locals[i]->handle == player) {
            _sync.SetLocalDelay(player, delay);
        }
    }
}

void Gekko::GameSession::SetNetAdapter(GekkoNetAdapter* adapter)
{
    _host = adapter;
}

i32 Gekko::GameSession::AddActor(GekkoPlayerType type, GekkoNetAddress* addr)
{
    const i32 ERR = -1;
    std::unique_ptr<NetAddress> address;

    if (addr) {
        address = std::make_unique<NetAddress>(addr->data, addr->size);
    }

    if (type == GekkoSpectator) {
        if (_msg.spectators.size() >= _config.max_spectators) {
            return ERR;
        }

        u32 new_handle = _config.num_players + (u32)_msg.spectators.size();
        _msg.spectators.push_back(std::make_unique<Player>(new_handle, type, address.get()));

        return new_handle;
    }
    else {
        if (_started || _msg.locals.size() + _msg.remotes.size() >= _config.num_players) {
            return ERR;
        }

        u32 new_handle = (u32)(_msg.locals.size() + _msg.remotes.size());

        if (type == GekkoLocalPlayer) {
            _msg.locals.push_back(std::make_unique<Player>(new_handle, type, address.get()));
        }
        else {
            // require an address when specifing a remote player
            if (addr == nullptr) {
                return ERR;
            }

            _msg.remotes.push_back(std::make_unique<Player>(new_handle, type, address.get()));
            _sync.SetInputPredictionWindow(new_handle, _config.input_prediction_window);
        }

        return new_handle;
    }
}

bool Gekko::GameSession::DisconnectActor(i32 actor)
{
    if (!_msg.DisconnectActor(actor)) {
        return false;
    }

    // flush right away so the disconnect gets sent even
    // when the session isnt updated after this call.
    if (_host) {
        _msg.SendPendingOutput(_host);
    }

    return true;
}

void Gekko::GameSession::SetDisconnectTimeout(u32 timeout)
{
    _msg.SetDisconnectTimeout(timeout);
}

void Gekko::GameSession::SetDisconnectedInput(const void* input)
{
    if (_disconnected_input && input) {
        std::memcpy(_disconnected_input.get(), input, _config.input_size);
    }
}

void Gekko::GameSession::AddLocalInput(i32 player, void* input)
{
    u8* inp = (u8*)input;

    for (u32 i = 0; i < _msg.locals.size(); i++) {
        if (_msg.locals[i]->handle == player) {
            _sync.AddLocalInput(player, inp);
            break;
        }
    }
}

bool Gekko::GameSession::AddLocalInputAt(i32 player, void* input, i32 frame)
{
    for (u32 i = 0; i < _msg.locals.size(); i++) {
        if (_msg.locals[i]->handle == player) {
            return _sync.AddLocalInputAt(player, (u8*)input, frame);
        }
    }
    return false;
}

void Gekko::GameSession::SendLocalInputsNow()
{
    if (!_host || !_started) {
        return;
    }
    const Frame first = _msg.GetLastAddedInput(false) + 1;
    if (!QueueLocalInputs()) {
        return;
    }
    // the frame advantage of these frames is recorded at the next poll, once the peer's inputs
    // that came by then are in (recorded here, between polls, it counts the peer a frame behind).
    if (_adv_unrecorded_from == GameInput::NULL_FRAME) {
        _adv_unrecorded_from = first;
    }
    _msg.SendInputsToRemotes(_host);
}

void Gekko::GameSession::SendLocalInputsAndRecordAdv()
{
    if (!_host || !_started) {
        return;
    }
    const Frame first = _msg.GetLastAddedInput(false) + 1;
    if (!QueueLocalInputs()) {
        return;
    }
    RecordLocalAdvantage(first);
    _adv_unrecorded_from = GameInput::NULL_FRAME;
    _adv_recorded_for_poll = true;
    _msg.SendInputsToRemotes(_host);
}

i32 Gekko::GameSession::LocalInputFrame(i32 player)
{
    return _sync.GetLastLocalInput(player);
}

i32 Gekko::GameSession::CurrentFrame()
{
    return _sync.GetCurrentFrame();
}

void Gekko::GameSession::ReceiveOnly()
{
    if (!_host) {
        return;
    }
    _msg.session_events.ResetIfRetrieved();
    int length = 0;
    auto data = _host->receive_data(&length);
    _msg.HandleData(_host, data, length);
    HandleReceivedInputs();
}

bool Gekko::GameSession::ReceivedInput(i32 player, i32 frame, void* input)
{
    for (auto& remote : _msg.remotes) {
        if (remote->handle == player) {
            return _sync.GetReceivedInput(player, frame, (u8*)input);
        }
    }
    return false;
}

void Gekko::GameSession::SetAdvantageDelayBias(i32 frames)
{
    _adv_delay_bias = frames;
}

bool Gekko::GameSession::AcceptLateInput(i32 player, i32 frame)
{
    // a disconnected player's inputs are settled by claims, not by arrival.
    if (_msg.GetDisconnectHoldFrame() != INT32_MAX) {
        return false;
    }
    for (auto& remote : _msg.remotes) {
        if (remote->handle == player) {
            return _sync.AcceptLateInput(player, frame);
        }
    }
    return false;
}

void Gekko::GameSession::AddInputSuggestion(i32 player, i32 frame, u32 seq, const void* input)
{
    // a remote player's only; a disconnected player's inputs are settled by claims.
    if (_msg.GetDisconnectHoldFrame() != INT32_MAX) {
        return;
    }
    for (auto& remote : _msg.remotes) {
        if (remote->handle == player) {
            _sync.AddSuggestion(player, frame, seq, (const u8*)input);
            return;
        }
    }
}

void Gekko::GameSession::SuggestionStats(GekkoSuggestionStats* stats)
{
    for (auto& remote : _msg.remotes) {
        const GekkoSuggestionStats* s = _sync.GetSuggestionStats(remote->handle);
        if (!s) {
            continue;
        }
        stats->received += s->received;
        stats->stale += s->stale;
        stats->changed += s->changed;
        stats->checked += s->checked;
        stats->wrong += s->wrong;
        stats->helped += s->helped;
        stats->hurt += s->hurt;
        stats->shown_wrong += s->shown_wrong;
        stats->worse += s->worse;
        stats->ignored += s->ignored;
    }
}

void Gekko::GameSession::SetLocalDelayInput(i32 player, const void* input)
{
    for (u32 i = 0; i < _msg.locals.size(); i++) {
        if (_msg.locals[i]->handle == player) {
            _sync.SetDelayFillInput(player, (const u8*)input);
        }
    }
}

void Gekko::GameSession::SetFrameLimit(i32 frame)
{
    _frame_limit = frame < 0 ? INT32_MAX : frame;
}

i32 Gekko::GameSession::ConfirmedFrame()
{
    if (!_started) {
        return GameInput::NULL_FRAME;
    }
    return GetConfirmedFrame();
}

i32 Gekko::GameSession::RollbackFrames()
{
    if (!_started || !RollbackPending()) {
        return 0;
    }
    // HandleRollback re-runs the frames from the first mispredicted one to the last one run.
    return std::max<i32>(1, _sync.GetCurrentFrame() - _sync.GetMinIncorrectFrame());
}

GekkoGameEvent** Gekko::GameSession::UpdateSession(i32* count)
{
    // reset the session events the user has already seen (not ones a network poll raised since)
    _msg.session_events.ResetIfRetrieved();

    // connection Handling
    Poll();

    // clear GameEvents
    _game_events.Clear();

    // gameplay
    if (AllActorsValid()) {
        // reset the game event buffer before doing anything else
        _game_events.Reset();

        // add inputs so we can continue the session.
        AddDisconnectedPlayerInputs();

        // rewind any runahead frames from the previous tick
        RewindRunahead();

        // store the frames that went by for the replay
        UpdateRecording();

        // check if we need to rollback
        HandleRollback();

        // check if we need to save the confirmed frame
        HandleSavingConfirmedFrame();

        // send a healthcheck if applicable
        SendSessionHealthCheck();

        // check if the session is still doing alright.
        SessionIntegrityCheck();

        // then advance the session
        if (!ShouldStallAdvance() && _game_events.AddAdvanceEvent(_sync, false, _runahead_frames > 0)) {
            if (!_config.limited_saving) {
                _game_events.AddSaveEvent(_sync, _storage, &_last_saved_frame);
            }
            _sync.IncrementFrame();
            _adv_recorded_for_poll = false;
        }

        // run ahead if configured
        HandleRunahead();
    }

    *count = _game_events.Count();
    return _game_events.Data();
}

GekkoSessionEvent** Gekko::GameSession::Events(i32* count)
{
    *count = (i32)_msg.session_events.GetRecentEvents().size();
    return _msg.session_events.GetRecentEvents().data();
}

f32 Gekko::GameSession::FramesAhead()
{
    if (!_started) {
        return 0.f;
    }

    // with 3+ players an average divided one peer's gap by the number of remotes (upstream
    // GekkoNet #59). Ahead of some peer by more than half a frame: the largest advantage, the gap to
    // the slowest peer, as upstream's #60. Otherwise the smallest, the gap to the peer furthest
    // ahead (Slippi's CalcTimeOffsetUs takes the smallest always), so the peers behind one that ran
    // ahead catch up instead of reading ~0 against each other. 2 players: the one advantage.
    constexpr f32 AHEAD_OF_SOME_PEER = 0.5f;
    bool found = false;
    f32 most = 0.f, least = 0.f;
    for (auto& remote : _msg.remotes) {
        if (remote->GetStatus() == Connected) {
            const f32 adv = remote->adv_history.GetAverageAdvantage();
            most = found ? std::max(most, adv) : adv;
            least = found ? std::min(least, adv) : adv;
            found = true;
        }
    }
    return most > AHEAD_OF_SOME_PEER ? most : least;
}

void Gekko::GameSession::NetworkStats(i32 player, GekkoNetworkStats* stats)
{
    std::vector<std::unique_ptr<Player>>* current = &_msg.remotes;

    for (u32 i = 0; i < 2; i++)
    {
        if (i == 1) {
            current = &_msg.spectators;
        }

        for (auto& actor : *current) {
            if (actor->handle == player) {
                actor->stats.UpdateBandwidth();
                stats->kb_sent = actor->stats.kb_sent_per_sec;
                stats->kb_received = actor->stats.kb_received_per_sec;
                stats->last_ping = actor->stats.LastRTT();
                stats->jitter = actor->stats.CalculateJitter();
                stats->avg_ping = actor->stats.CalculateAvgRTT();
                stats->acked_frame = actor->stats.last_acked_frame;
                stats->received_frame = i == 0 ? _sync.GetLastReceivedFrom(actor->handle) : -1;
                stats->dropped_packets = (unsigned int)_msg.GetDroppedPackets();
                return;
            }
        }
    }
}

void Gekko::GameSession::NetworkPoll()
{
    // a poll may raise session events too: start a new batch only once the last one was read.
    _msg.session_events.ResetIfRetrieved();
    Poll();
}

bool Gekko::GameSession::StartRecording(bool save_initial_state, bool disable_compression)
{
    return _replay.StartRecording(_config, _sync.GetCurrentFrame(), save_initial_state, disable_compression);
}

const u8* Gekko::GameSession::StopRecording(u32& length)
{
    return _replay.StopRecording(length);
}

void Gekko::GameSession::UpdateRecording()
{
    if (!_replay.IsRecording()) {
        return;
    }

    if (_replay.NeedsState()) {
        RecordInitialState();
    }

    _replay.RecordInputs(_sync);
}

void Gekko::GameSession::RecordInitialState()
{
    const Frame current = _sync.GetCurrentFrame();
    const Frame confirmed = GetConfirmedFrame();
    const Frame incorrect = _sync.GetMinIncorrectFrame();

    Frame stored = confirmed;

    if (incorrect != GameInput::NULL_FRAME) {
        stored = std::min(stored, incorrect - 1);
    }

    if (_config.limited_saving) {
        stored = std::min(stored, _last_saved_frame);
    }

    if (stored >= 0) {
        auto saved = _storage.GetState(stored);

        if (saved->frame == stored && saved->state_len > 0) {
            _replay.RecordState(saved->state.get(), saved->state_len, stored);
            return;
        }
    }

    if (current - 1 > confirmed || incorrect != GameInput::NULL_FRAME) {
        return;
    }

    _game_events.AddStateSaveEvent(current - 1, _replay.PendingState());
}

void Gekko::GameSession::HandleSavingConfirmedFrame()
{
    if (!ConfirmedSaveDue()) {
        return;
    }

    const Frame confirmed_frame = GetConfirmedFrame();
    const Frame current = _sync.GetCurrentFrame();

    assert(_last_saved_frame < confirmed_frame);

    const Frame sync_frame = _last_saved_frame;
    const Frame frame_to_save = std::min(current - 1, confirmed_frame);

    _sync.SetCurrentFrame(sync_frame);
    _game_events.AddLoadEvent(_sync, _storage);
    _sync.IncrementFrame();

    for (Frame frame = sync_frame + 1; frame < current; frame++) {
        _game_events.AddAdvanceEvent(_sync, true);
        if (frame == frame_to_save) {
            _game_events.AddSaveEvent(_sync, _storage, &_last_saved_frame);
        }
        _sync.IncrementFrame();
    }

    // make sure that we are back where we started.
    assert(_sync.GetCurrentFrame() == current);
}

void Gekko::GameSession::SendSessionHealthCheck()
{
    if (!_config.desync_detection) {
        return;
    }

    const Frame current = _sync.GetCurrentFrame();
    const Frame confirmed = (current - _config.input_prediction_window) - 1;

    if (confirmed <= GameInput::NULL_FRAME) {
        return;
    }

    if (confirmed <= _last_sent_healthcheck) {
        return;
    }

    auto sav = _storage.GetState(confirmed);

    assert(sav->frame == confirmed);

    _last_sent_healthcheck = confirmed;

    _msg.local_health[confirmed] = sav->checksum;

    _msg.SendSessionHealth(confirmed, sav->checksum);

    // the map is ordered by frame: only its front can be older than the window. (walking all of
    // its ~100 nodes every frame, cold in the cache after a frame of emulation, cost a few us.)
    auto& health = _msg.local_health;
    health.erase(health.begin(), health.lower_bound(confirmed - 100));
}

void Gekko::GameSession::SendNetworkHealthCheck()
{
    _msg.SendNetworkHealth();
}

void Gekko::GameSession::SessionIntegrityCheck()
{
    if (!_config.desync_detection) {
        return;
    }

    // compare every checksum a remote sent whose frame we have one for, then forget the remote's.
    // a remote's map holds only the few it sent that we could not compare yet, so start from those
    // instead of looking up each of our ~100 frames in every remote's map. events in the same order
    // as before: by frame, then by remote.
    _health_matches.clear();
    for (u32 r = 0; r < (u32)_msg.remotes.size(); r++) {
        for (const auto& [frame, checksum] : _msg.remotes[r]->session_health) {
            if (_msg.local_health.count(frame)) {
                _health_matches.push_back({frame, r});
            }
        }
    }
    if (_health_matches.empty()) {
        return;
    }
    std::sort(_health_matches.begin(), _health_matches.end(), [](const auto& x, const auto& y) {
        return x.frame != y.frame ? x.frame < y.frame : x.remote < y.remote;
    });
    for (const auto& m : _health_matches) {
        auto& player = _msg.remotes[m.remote];
        const u32 local = _msg.local_health[m.frame];
        auto iter = player->session_health.find(m.frame);
        if (iter->second != local) {
            _msg.session_events.AddDesyncDetectedEvent(m.frame, player->handle, local, iter->second);
        }
        player->session_health.erase(iter);
    }
}

void Gekko::GameSession::AddDisconnectedPlayerInputs()
{
    const Frame current = _sync.GetCurrentFrame();

    for (auto& player : _msg.remotes) {
        if (player->GetStatus() != Disconnected) {
            continue;
        }

        const Handle handle = player->handle;
        const Frame disc_frame = player->disconnect_frame;

        auto& input_q = _msg.GetNetPlayerQueue(handle);
        const Frame last_added = _msg.GetLastAddedInputFrom(handle);
        const Frame oldest = last_added - (Frame)input_q.size() + 1;

        // when a claim raised the agreed frame, replace the neutral inputs the
        // session already used with the real ones so a rollback corrects it.
        if (player->applied_disconnect_frame != INT32_MAX &&
            player->applied_disconnect_frame < disc_frame) {
            const Frame received = _sync.GetLastReceivedFrom(handle);
            const Frame raised_up_to = std::min(disc_frame, received);
            INFO_LOG_FMT(BRAWLBACK, "GekkoNet: player {} raised {} -> {}, overwriting to {}",
                         handle, player->applied_disconnect_frame, disc_frame, raised_up_to);
            for (Frame frame = player->applied_disconnect_frame + 1; frame <= raised_up_to; frame++) {
                if (frame >= oldest && frame <= last_added) {
                    _sync.OverwriteInput(handle, input_q[frame - oldest].get(), frame);
                }
            }
        }
        player->applied_disconnect_frame = disc_frame;

        // use the inputs we hold up to the agreed frame, neutral input afterwards.
        // include the current frame itself, lockstep cant predict its way past it.
        const Frame last_recv = _sync.GetLastReceivedFrom(handle) + 1;

        for (Frame frame = last_recv; frame <= current; frame++) {
            if (frame <= disc_frame && frame >= oldest && frame <= last_added) {
                _sync.AddRemoteInput(handle, input_q[frame - oldest].get(), frame);
            }
            else {
                _sync.AddRemoteInput(handle, _disconnected_input.get(), frame);
            }
        }
    }
}

void Gekko::GameSession::SendSpectatorInputs()
{
    // a session without room for spectators never gets one (AddActor): no queue to fill, which
    // copied every confirmed frame's inputs through a few allocations for nobody.
    if (_config.max_spectators == 0) {
        return;
    }

    const Frame current = _msg.GetLastAddedInput(true) + 1;
    const Frame confirmed = GetConfirmedFrame();

    std::unique_ptr<u8[]> inputs;
    for (Frame frame = current; frame <= confirmed; frame++) {
        if (!_sync.GetSpectatorInputs(inputs, frame)) {
            break;
        }
        _msg.AddSpectatorInput(frame, inputs.get());
    }
}

void Gekko::GameSession::HandleRollback()
{
    Frame current = _sync.GetCurrentFrame();
    if (_last_saved_frame == GameInput::NULL_FRAME - 1) {
        _sync.SetCurrentFrame(current - 1);
        _game_events.AddSaveEvent(_sync, _storage, &_last_saved_frame);
        _sync.IncrementFrame();
    }

    if (!RollbackPending()) {
        return;
    }

    current = _sync.GetCurrentFrame();
    const Frame min = _sync.GetMinIncorrectFrame();

    const Frame sync_frame = _config.limited_saving ? _last_saved_frame : min - 1;
    // never keep a save beyond the confirmed frame, a disconnect claim may
    // still change inputs past it and the save would bake in the wrong ones.
    const Frame frame_to_save = std::min(std::min(current - 1, min), GetConfirmedFrame());

    // load the sync frame
    _sync.SetCurrentFrame(sync_frame);
    _game_events.AddLoadEvent(_sync, _storage);
    _sync.IncrementFrame();

    for (Frame frame = sync_frame + 1; frame < current; frame++) {
        _game_events.AddAdvanceEvent(_sync, true);
        if (!_config.limited_saving || frame == frame_to_save) {
            _game_events.AddSaveEvent(_sync, _storage, &_last_saved_frame);
        }
        _sync.IncrementFrame();
    }

    // clear the marked mispredictions up to this point in the input buffer
    _sync.ClearIncorrectFramesUpTo(current);

    // make sure that we are back where we started.
    assert(_sync.GetCurrentFrame() == current);
}

void Gekko::GameSession::Poll()
{
    // return if no host is defined.
    if (!_host) {
        return;
    }

    // fetch data from network
    int length = 0;
    auto data = _host->receive_data(&length);

    // process the data we received
    _msg.HandleData(_host, data, length);

    // handle received inputs
    HandleReceivedInputs();

    // add local input for the network
    SendLocalInputs();

    // send inputs to spectators
    SendSpectatorInputs();

    // send network health update
    SendNetworkHealthCheck();

    // now send data
    _msg.SendPendingOutput(_host);
}

bool Gekko::GameSession::AllActorsValid()
{
    if (!_started) {
        if (!_msg.CheckStatusActors()) {
            return false;
        }

        // if none returned that the session is ready!
        _msg.session_events.AddSessionStartedEvent();

        _started = true;

        return true;
    }

    return true;
}

void Gekko::GameSession::HandleReceivedInputs()
{
    for (auto& remote : _msg.remotes) {
        if (remote->GetStatus() != Connected) continue;

        {
            auto handle = remote->handle;
            const Frame last_recv = _sync.GetLastReceivedFrom(handle) + 1;
            const Frame last_added = _msg.GetLastAddedInputFrom(handle);

            assert(last_added - last_recv <= 128); // more then 128 frames behind sounds incorrect.

            auto& input_q = _msg.GetNetPlayerQueue(handle);
            const Frame min_frame = last_added - (i32)input_q.size() + 1;
            const Frame current_frame = _sync.GetCurrentFrame();
            const Frame local_delay = (Frame)GetMinLocalDelay() + _adv_delay_bias;
            if (last_recv < min_frame && last_recv <= last_added) {
                WARN_LOG_FMT(BRAWLBACK,
                             "GekkoNet: inputs {}..{} from player {} are gone from the queue "
                             "(holds {}..{})",
                             last_recv, min_frame - 1, handle, min_frame, last_added);
            }
            Frame acked = GameInput::NULL_FRAME;
            for (int i = last_recv; i <= last_added; i++) {
                if (i >= min_frame) {
                    int current_idx = i - min_frame;
                    u8* input = input_q[current_idx].get();
                    _sync.AddRemoteInput(handle, input, i);
                    acked = i;
                }
            }
            // one ack for the newest frame: acks are cumulative and the peer only takes a newer
            // one (and its frame advantage), so an ack per frame added nothing but packets.
            if (acked != GameInput::NULL_FRAME) {
                // + delay (as upstream GekkoNet): the frame advantage then carries this
                // player's delay, so time sync runs a high-delay player behind its peer and
                // each peer rolls back about (latency - its own delay), not its peer's.
                const Frame adv_frame = current_frame + (_adv_recorded_for_poll ? 1 : 0);
                const i8 local_adv = (i8)(adv_frame - acked + local_delay);
                _msg.SendInputAck(handle, acked, local_adv);
            }
        }
    }
}

void Gekko::GameSession::RecordLocalAdvantage(Frame frame)
{
    const Frame current_frame = _sync.GetCurrentFrame();
    const Frame delay = GetMinLocalDelay();
    for (auto& remote : _msg.remotes) {
        if (remote->GetStatus() == Connected) {
            const i8 local_adv = (i8)(current_frame - _sync.GetLastReceivedFrom(remote->handle) +
                                      delay + _adv_delay_bias);
            remote->adv_history.SetLocalAdvantage(local_adv);
            remote->adv_history.Update(frame);
        }
    }
}

void Gekko::GameSession::SendLocalInputs()
{
    if (!_msg.locals.empty() && _started) {
        const Frame first_new = _msg.GetLastAddedInput(false) + 1;
        const bool queued = QueueLocalInputs();

        // the advantage snapshot once per new local input frame: inputs SendLocalInputsNow sent
        // since the last poll get theirs now.
        Frame current;
        if (_adv_unrecorded_from != GameInput::NULL_FRAME) {
            current = _adv_unrecorded_from;
            _adv_unrecorded_from = GameInput::NULL_FRAME;
        } else if (queued) {
            current = first_new;
        } else {
            return;
        }

        RecordLocalAdvantage(current);
    }
}

bool Gekko::GameSession::QueueLocalInputs()
{
    if (_msg.locals.empty()) {
        return false;
    }
    const Frame first = _msg.GetLastAddedInput(false) + 1;
    auto input = std::make_unique<u8[]>(_config.input_size);
    bool queued = false;
    for (Frame frame = first; frame <= first + 255; frame++) {
        for (auto& player : _msg.locals) {
            if (!_sync.GetLocalInput(player->handle, input, frame)) {
                return queued;
            }
        }
        for (auto& player : _msg.locals) {
            _sync.GetLocalInput(player->handle, input, frame);
            _msg.AddInput(frame, player->handle, input.get());
        }
        queued = true;
    }
    return queued;
}

u8 Gekko::GameSession::GetMinLocalDelay()
{
    u8 min = UINT8_MAX;
    for (auto& player : _msg.locals) {
        min = std::min(_sync.GetLocalDelay(player->handle), min);
    }
    return min;
}

bool Gekko::GameSession::IsPlayingLocally()
{
    return _msg.remotes.empty() && !_msg.locals.empty();
}

bool Gekko::GameSession::IsLockstepActive() const
{
    return _config.input_prediction_window == 0;
}

bool Gekko::GameSession::RollbackPending()
{
    if (IsLockstepActive() || IsPlayingLocally()) {
        return false;
    }

    return _sync.GetMinIncorrectFrame() != GameInput::NULL_FRAME;
}

bool Gekko::GameSession::ConfirmedSaveDue()
{
    if (IsLockstepActive() || !_config.limited_saving || IsPlayingLocally()) {
        return false;
    }

    const Frame diff = _sync.GetCurrentFrame() - (_last_saved_frame + 1);
    return diff > _config.input_prediction_window;
}

Frame Gekko::GameSession::GetConfirmedFrame()
{
    // hold back confirmation while a disconnected players inputs may still grow.
    return std::min(_msg.GetDisconnectHoldFrame(), _sync.GetMinReceivedFrame());
}

bool Gekko::GameSession::ShouldStallAdvance()
{
    // the user stops the session at a frame (rollbacks of earlier frames still run).
    if (_sync.GetCurrentFrame() >= _frame_limit) {
        return true;
    }

    // while the claims for a disconnected player are settling a peer may still
    // carry more inputs, dont outrun what the session can roll back to.
    const Frame hold = _msg.GetDisconnectHoldFrame();

    if (hold == INT32_MAX) {
        return false;
    }

    return _sync.GetCurrentFrame() - hold > (Frame)_config.input_prediction_window;
}

void Gekko::GameSession::RewindRunahead()
{
    if (_runahead_start_frame == GameInput::NULL_FRAME) {
        return;
    }

    _runahead_start_frame = GameInput::NULL_FRAME;

    // a rollback or confirmed save will load+resim this frame, so dont load twice.
    if (RollbackPending() || ConfirmedSaveDue()) {
        return;
    }

    _game_events.AddRunaheadLoadEvent(_storage);
}

void Gekko::GameSession::HandleRunahead()
{
    if ((IsLockstepActive() && !IsPlayingLocally()) || _runahead_frames == 0) {
        return;
    }

    _runahead_start_frame = _sync.GetCurrentFrame();
    _game_events.AddRunaheadSaveEvent(_sync, _storage);

    _sync.SetRunaheadMode(true);
    for (u8 i = 0; i < _runahead_frames; i++) {
        const bool is_display_frame = (i == _runahead_frames - 1);
        if (!_game_events.AddAdvanceEvent(_sync, false, !is_display_frame)) {
            break;
        }
        _sync.IncrementFrame();
    }
    _sync.SetRunaheadMode(false);

    // Reset back to the real frame so AddLocalInput and network logic see the correct frame
    _sync.SetCurrentFrame(_runahead_start_frame);
}
