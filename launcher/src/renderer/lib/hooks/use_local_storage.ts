import { useCallback, useEffect, useState } from "react";

const LOCAL_STORAGE_EVENT = "ppo-local-storage";

const loadStoredValue = <T>(key: string, defaultValue: T): T => {
  try {
    const stored = localStorage.getItem(key);
    if (stored !== null) {
      const parsed = JSON.parse(stored);
      if (typeof parsed === typeof defaultValue) {
        return parsed as T;
      }
    }
  } catch {
    // Ignore parse errors
  }
  return defaultValue;
};

const storeValue = <T>(key: string, value: T): void => {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Ignore storage errors
  }
};

export function useLocalStorage<T>(key: string, defaultValue: T) {
  const [value, setRawValue] = useState<T>(() => loadStoredValue(key, defaultValue));

  const setValue = useCallback(
    (next: T | ((prev: T) => T)) => {
      setRawValue((prev) => {
        const resolved = typeof next === "function" ? (next as (prev: T) => T)(prev) : next;
        storeValue(key, resolved);
        queueMicrotask(() => {
          window.dispatchEvent(new CustomEvent(LOCAL_STORAGE_EVENT, { detail: { key, value: resolved } }));
        });
        return resolved;
      });
    },
    [key],
  );

  useEffect(() => {
    const onCustom = (event: Event) => {
      const detail = (event as CustomEvent<{ key: string; value: T }>).detail;
      if (detail?.key === key) {
        setRawValue((prev) => (Object.is(prev, detail.value) ? prev : detail.value));
      }
    };
    const onStorage = (event: StorageEvent) => {
      if (event.key === key) {
        setRawValue(loadStoredValue(key, defaultValue));
      }
    };
    window.addEventListener(LOCAL_STORAGE_EVENT, onCustom);
    window.addEventListener("storage", onStorage);
    return () => {
      window.removeEventListener(LOCAL_STORAGE_EVENT, onCustom);
      window.removeEventListener("storage", onStorage);
    };
  }, [key, defaultValue]);

  return [value, setValue] as const;
}
