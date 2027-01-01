/** The part of a name people are called by, as two letters. It helps the eye find a row; the name beside it says who. */
export function Initials({ name }: { name: string }) {
  return <i className="initials" aria-hidden="true">{name.trim().split(/\s+/).slice(-2).map(word => word[0]).join("").toLocaleUpperCase("vi")}</i>;
}
