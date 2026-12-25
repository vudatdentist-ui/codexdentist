import type { ReactNode } from "react";
import { EmptyState } from "./EmptyState";

export type DataColumn<Row> = {
  align?: "end";
  cell: (row: Row) => ReactNode;
  header: string;
  key: string;
};

/** A real table on wide screens; on phones each row becomes a card labelled by its headers. */
export function DataTable<Row>({ caption, columns, empty, rowKey, rows }: {
  caption: string;
  /** The first column names the row. */
  columns: Array<DataColumn<Row>>;
  empty: string;
  rowKey: (row: Row) => string;
  rows: Row[];
}) {
  if (rows.length === 0) return <EmptyState label={empty} />;
  const [name, ...rest] = columns;
  return (
    <table className="data-table">
      <caption className="visually-hidden">{caption}</caption>
      <thead>
        <tr>{columns.map(column => <th className={column.align} key={column.key} scope="col">{column.header}</th>)}</tr>
      </thead>
      <tbody>
        {rows.map(row => <tr key={rowKey(row)}>
          <th scope="row">{name.cell(row)}</th>
          {rest.map(column => <td className={column.align} data-label={column.header} key={column.key}>{column.cell(row)}</td>)}
        </tr>)}
      </tbody>
    </table>
  );
}
