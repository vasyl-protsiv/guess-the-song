export default function Messages({ messages }) {
  return (
    <div style={{maxHeight: "160px", overflow: "auto", border: "1px solid #ddd", padding: "8px"}}>
      {messages.map((msg, i) => (
        <div key={i}>{msg}</div>
      ))}
    </div>
  );
}

