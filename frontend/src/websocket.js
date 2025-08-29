export function createWebSocket(onMessage) {
  const proto = (location.protocol === 'https:') ? 'wss' : 'ws';
  const ws = new WebSocket(`${proto}://${location.host}/ws`);

  ws.onmessage = (ev) => {
    try {
      const pkt = JSON.parse(ev.data);
      onMessage(pkt);
    } catch (err) {
      console.error("Invalid packet", err);
    }
  };

  return ws;
}

