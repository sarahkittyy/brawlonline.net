/*
 * Typesafe IPC implementation based on:
 * https://github.com/paneron/paneron/blob/c61ac90f42851e0bd0930338a50c46164aec191b/src/ipc.ts
 *
 * Author: Anton Strogonoff (strogonoff)
 * License: MIT
 */

import { invoke, off, on } from "tauri/bridge/host";

const endpointsRegistered = new Set<string>();

type EndpointMaker = {
  /**
   * Creates a “main endpoint”: a call the page makes, which the app answers (e.g., in response to
   * user actions, or for one-off data queries).
   */
  main: <I extends Payload, O extends Payload>(
    name: string,
    requestPayload: I,
    responsePayload: O,
  ) => MainEndpoint<I, O>;

  /**
   * Creates a “renderer endpoint”: an event the app sends to the page (e.g., to notify the GUI
   * about some change in data), which can have many handlers.
   */
  renderer: <I extends Payload>(name: string, payload: I) => RendererEndpoint<I>;
};

export type EmptyPayload = Record<never, never>;

export type SuccessPayload = { success: true };

type Payload = Record<string, any>;

type BoundHandler = {
  /**
   * Make sure to call this to avoid runaway listener accumulation,
   * unless you know that this handler will persist until application quits.
   */
  destroy: () => void;
};

export type MainEndpointResponse<O extends Payload> = {
  result: O;
};

/** An endpoint the app answers. */
type MainEndpoint<I extends Payload, O extends Payload> = {
  renderer: {
    /**
     * Calls the app's handler of this endpoint. Use for data-modifying calls, or one-off data queries.
     */
    trigger: (payload: I) => Promise<MainEndpointResponse<O>>;
  };
};

/** Renderer endpoint handler function. Not expected to return anything back to the app. */
export type RendererHandler<I extends Payload> = (params: I) => Promise<void>;

/** An event the app sends to the page. */
type RendererEndpoint<I extends Payload> = {
  renderer: {
    /**
     * Defines an async handler function, which will fire any time the app sends this event.
     *
     * NOTE: Must use with caution, and make sure to clean up the handler.
     */
    handle: (handler: RendererHandler<I>) => BoundHandler;
  };
};

/**
 * Placeholder for inferred generic type arguments.
 * See `makeEndpoint`’s docs for example usage.
 * Approach suggested by https://medium.com/@nandiinbao/partial-type-argument-inference-in-typescript-and-workarounds-for-it-d7c772788b2e
 */
export const _ = <unknown>null;

function register(name: string): void {
  if (endpointsRegistered.has(name)) {
    throw new Error(`Attempt to register duplicate endpoint: ${name}`);
  }
  endpointsRegistered.add(name);
}

/**
 * Factory functions for creating _endpoints_: the page's typed calls to the app, and the app's
 * typed events to the page. Each module defines its endpoints in its ipc.ts (the channel names the
 * app's handlers answer on) and calls them from its api.ts.
 *
 * ### Example of creating & using a main endpoint:
 *
 * ```typescript
 *   // some_module/ipc.ts
 *   import { _, makeEndpoint } from 'utils/ipc'
 *   export const doSomething = makeEndpoint.main(
 *     'do-something',
 *     <{ foo: string }>_,
 *     <{ bar: number }>_)
 *
 *   // some_module/api.ts
 *   async function handleClick() {
 *     // TS will warn you if you don’t pass `{ foo: string }`
 *     const { result } = await doSomething.renderer!.trigger({ foo: 'hello world' })
 *     // Here, the type of `result` is known to be `{ bar: number }`
 *   }
 * ```
 */
export const makeEndpoint: EndpointMaker = {
  main: <I extends Payload, O extends Payload>(name: string, _: I, __: O): MainEndpoint<I, O> => {
    register(name);
    return {
      renderer: {
        trigger: async (payload: I): Promise<MainEndpointResponse<O>> => {
          return (await invoke(name, payload)) as MainEndpointResponse<O>;
        },
      },
    };
  },

  renderer: <I extends Payload>(name: string, _: I): RendererEndpoint<I> => {
    register(name);
    return {
      renderer: {
        handle: (handler) => {
          const listener = async (payload: unknown): Promise<void> => {
            await handler(payload as I);
          };
          on(name, listener);
          return {
            destroy: () => {
              off(name, listener);
            },
          };
        },
      },
    };
  },
};
