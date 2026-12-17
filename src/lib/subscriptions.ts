// Event handlers may be registered asynchronously. Clean up completed registrations
// if a later one fails, including those that resolve after disposal.
export function subscriptions() {
  let closed = false;
  const cleanups = new Set<() => void>();

  function close() {
    if (closed) return;
    closed = true;
    for (const unsubscribe of cleanups) {
      try { unsubscribe(); } catch { /* Continue releasing the remaining listeners. */ }
    }
    cleanups.clear();
  }

  async function add(pending: Promise<() => void>) {
    try {
      const unsubscribe = await pending;
      if (closed) unsubscribe();
      else cleanups.add(unsubscribe);
    } catch (error) {
      close();
      throw error;
    }
  }

  return { close, add };
}
