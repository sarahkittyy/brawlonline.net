#pragma once
#include "wii/chat_crypto.h"
// The slow part of chat: one job at a time goes to the worker thread and comes back. The game's thread owns a
// job before it is handed over and after it is done, the worker only in between.
namespace wii { namespace chat {
using chatcrypto::byte;
enum class Kind : byte { None,Identity,NewGroup,CheckKey,Message,Say,SignKey,SignOpen };
enum class Got : byte { Ok,Box,Plain,Replay,Signature };
struct Job {
    Kind kind;
    bool ok,paired;                           // CheckKey: the signature is good; a pair key came out
    Got got;                                  // Message
    byte readers;                             // Say
    unsigned epoch;                           // a result for a group that is gone is thrown away
    const byte *seed,*identity;               // this player's identity; never changes once made
    char group[chatcrypto::MaxGroup+1],from[37],to[3][37];
    byte idKey[32],kx[32],secret[32],own[32],sig[64],pair[3][32];
    unsigned long long seq;                   // Message: the last one taken from this sender; Say: this one's
    unsigned textN; char text[chatcrypto::MaxText+1];
    unsigned boxN[3]; byte box[3][chatcrypto::MaxBox];
    chatcrypto::Opened plain;
};
// The sign-in screen's two (server: common::wii_signin). SignKey: a key pair for this one sign-in, `secret` and `own`.
// SignOpen: `ok`, and the account in `plain`, from mm's key `kx` and box[0]; the secret is wiped.
void run(Job& job,chatcrypto::Random& random);
// --- the worker (chat_thread.cpp, or a test that runs the job at once)
Job* idleJob();                               // null while one is under way
void submitJob();                             // hands the idle job over
bool jobDone();                               // true once per finished job; it is idle again after
bool wake();                                  // starts the worker before there is an account; false: no thread
// Anything a player or the network does at a time nobody can know. Mixed in before the next key.
void stir(unsigned a,unsigned b);
} }
