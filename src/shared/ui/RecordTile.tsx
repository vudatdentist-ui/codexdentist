export function RecordTile({ title, value }: { title: string; value: string }) {
  return (
    <div className="record-tile">
      <span>{title}</span>
      <strong>{value}</strong>
    </div>
  );
}
