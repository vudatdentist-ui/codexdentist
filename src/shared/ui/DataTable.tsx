import { useState, type ReactNode } from "react";
import { Button } from "./Button";
import { EmptyState } from "./EmptyState";

export type DataColumn<Row> = {
  align?: "end";
  cell: (row: Row) => ReactNode;
  /** Leave empty for a column of row actions. */
  header: string;
  key: string;
};

/** A real table on wide screens; on phones each row becomes a card labelled by its headers. */
export function DataTable<Row>({ caption, columns, empty, language = "vi", pageSize, rowKey, rows }: {
  caption: string;
  /** The first column names the row. */
  columns: Array<DataColumn<Row>>;
  empty: string;
  language?: "vi" | "en";
  /** Long lists open this many rows at a time. */
  pageSize?: number;
  rowKey: (row: Row) => string;
  rows: Row[];
}) {
  const [pages, setPages] = useState(1);
  if (rows.length === 0) return <EmptyState label={empty} />;
  const [name, ...rest] = columns;
  const shown = pageSize ? rows.slice(0, pages * pageSize) : rows;
  const waiting = rows.length - shown.length;
  return (
    <>
      <table className="data-table">
        <caption className="visually-hidden">{caption}</caption>
        <thead>
          <tr>{columns.map(column => <th className={column.align} key={column.key} scope="col">{column.header || <span className="visually-hidden">{language === "vi" ? "Thao tác" : "Actions"}</span>}</th>)}</tr>
        </thead>
        <tbody>
          {shown.map(row => <tr key={rowKey(row)}>
            <th scope="row">{name.cell(row)}</th>
            {rest.map(column => <td className={column.align} data-column={column.key} data-label={column.header || undefined} key={column.key}>{column.cell(row)}</td>)}
          </tr>)}
        </tbody>
      </table>
      {waiting > 0 ? (
        <Button className="data-table-more" onClick={() => setPages(pages + 1)}>
          {language === "vi" ? `Hiện thêm (còn ${waiting})` : `Show more (${waiting} left)`}
        </Button>
      ) : null}
    </>
  );
}
