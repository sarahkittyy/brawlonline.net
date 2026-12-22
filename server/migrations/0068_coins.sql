-- Coins (internal name; docs/design/coins-backend.md): a launcher balance that is never bought for
-- real money and never paid out. Only an admin grants them so far (`pp-admin coins grant`); players
-- pay each other from the launcher or through the Discord bot.
--
-- coin_balances holds each account's balance; coin_ledger every move, append-only, with the balance
-- after it. Every move is one transaction that takes the balance with
-- `UPDATE ... SET balance = balance - n WHERE uid = $1 AND balance >= n`, so a balance never goes
-- below zero (the CHECKs are the backstop).
CREATE TABLE coin_balances (
    uid        uuid        PRIMARY KEY REFERENCES users (uid) ON DELETE CASCADE,
    balance    bigint      NOT NULL DEFAULT 0 CHECK (balance >= 0),
    updated_at timestamptz NOT NULL DEFAULT now()
);
-- The bot's top list.
CREATE INDEX coin_balances_balance_idx ON coin_balances (balance DESC) WHERE balance > 0;

CREATE TABLE coin_ledger (
    id            bigserial   PRIMARY KEY,
    uid           uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    delta         bigint      NOT NULL CHECK (delta <> 0),
    balance_after bigint      NOT NULL CHECK (balance_after >= 0),
    -- grant/revoke: an admin; pay_out/pay_in: the two rows of one payment.
    kind          text        NOT NULL CHECK (kind IN ('grant', 'revoke', 'pay_out', 'pay_in')),
    -- The other player of a payment (NULL once that account is deleted, and for grants and revokes).
    counterparty  uuid        NULL REFERENCES users (uid) ON DELETE SET NULL,
    -- An admin's note (grants and revokes).
    note          text        NULL,
    -- Who made the move: launcher:<uid>, discord:<discord id>, admin-cli:<user>.
    actor         text        NOT NULL,
    -- A payment's idempotency key (the Discord interaction id, the launcher's request id): a retried
    -- payment with the same key from the same payer pays once. On the pay_out row only.
    idem_key      text        NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    CHECK ((kind IN ('grant', 'pay_in')) = (delta > 0)),
    CHECK (idem_key IS NULL OR kind = 'pay_out')
);
CREATE INDEX coin_ledger_uid_idx ON coin_ledger (uid, id DESC);
CREATE UNIQUE INDEX coin_ledger_idem_key_idx ON coin_ledger (uid, idem_key) WHERE idem_key IS NOT NULL;

-- Append-only: rows are never changed or deleted, except by an account's deletion (its own rows go
-- with it, ON DELETE CASCADE; the other side's counterparty becomes NULL, ON DELETE SET NULL). Those
-- run from the foreign key's own trigger, one trigger level down.
CREATE FUNCTION coin_ledger_append_only() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF pg_trigger_depth() > 1 THEN
        IF TG_OP = 'DELETE' THEN
            RETURN OLD;
        END IF;
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'coin_ledger is append-only';
END
$$;
CREATE TRIGGER coin_ledger_append_only BEFORE UPDATE OR DELETE ON coin_ledger
    FOR EACH ROW EXECUTE FUNCTION coin_ledger_append_only();
