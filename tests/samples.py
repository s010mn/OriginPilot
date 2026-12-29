import json
from pathlib import Path
import unittest


_runtime = {}
_source = Path(__file__).resolve().parents[1] / "assets" / "figures.py"
exec(compile(_source.read_text(encoding="utf-8-sig"), str(_source), "exec"), _runtime)
sample_tables = _runtime["_sample_tables"]


class Data:
    def __init__(self, values):
        self.values = values
        self.reads = []

    def GetData(self, *bounds):
        self.reads.append(bounds)
        if bounds:
            first, last = bounds
            return self.values[first:last + 1]
        return self.values


class Worksheet:
    name = "Observations"

    def __init__(self, rows, *columns):
        self.rows = rows
        self.cols = len(columns)
        self.obj = [Data(values) for values in columns]

    def get_label(self, column, label_type):
        return "Column {}".format(column)


class MatrixSheet:
    name = "Grid"
    xymap = [0, 2, 0, 1]

    def __init__(self, shape, *matrices):
        self.shape = shape
        self.depth = len(matrices)
        self.obj = self
        self.matrices = [Data(matrix) for matrix in matrices]

    def MatrixObjects(self, index):
        return self.matrices[index]


class Book(list):
    name = "Book"


class Project:
    def __init__(self, worksheets=(), matrix_sheets=()):
        self.books = {"w": [Book(worksheets)], "m": [Book(matrix_sheets)]}

    def pages(self, kind):
        return self.books[kind]


class Samples(unittest.TestCase):
    def test_worksheet_rows_aligned_and_empty_cells_preserved(self):
        sheet = Worksheet(5, [1, None, 3, 4, 5], ["压", "", float("nan")], [])
        sample, = sample_tables(Project([sheet]), 4)
        self.assertEqual((sample["rows"], sample["sampled"]), (5, 4))
        self.assertEqual([col["values"] for col in sample["columns"]],
                         [[1, None, 3, 4], ["压", "", None, None], [None] * 4])
        self.assertEqual(sheet.obj[0].reads, [(0, 3)])
        json.dumps(sample, allow_nan=False)

    def test_empty_worksheet_does_not_read_data(self):
        sheet = Worksheet(0, [])
        sample, = sample_tables(Project([sheet]), 1)
        self.assertEqual((sample["sampled"], sample["columns"][0]["values"]), (0, []))
        self.assertEqual(sheet.obj[0].reads, [])

    def test_matrix_preserves_shape_mapping_and_empty_cells(self):
        sheet = MatrixSheet((2, 3), [[1, float("nan"), 3], [4, 5, 6]],
                            [[7, 8, 9], [10, 11, 12]])
        first, second = sample_tables(Project(matrix_sheets=[sheet]), 1)
        self.assertEqual((first["rows"], first["columns"], first["sampled"]), (2, 3, 1))
        self.assertEqual(first["xy"], [0, 2, 0, 1])
        self.assertEqual(first["values"], [[1, None, 3]])
        self.assertEqual((second["index"], second["values"]), (2, [[7, 8, 9]]))

    def test_matrix_rejects_malformed_shapes(self):
        malformed = [([[1, 2]], "row count"), ([[1], [3, 4]], "column count")]
        for values, message in malformed:
            with self.subTest(values=values):
                project = Project(matrix_sheets=[MatrixSheet((2, 2), values)])
                with self.assertRaisesRegex(ValueError, message):
                    sample_tables(project, 1)

    def test_cell_budget_checked_before_reading(self):
        sheet = Worksheet(100000, [], [], [])
        with self.assertRaisesRegex(ValueError, "200000 cell"):
            sample_tables(Project([sheet]), 100000)
        self.assertFalse(any(column.reads for column in sheet.obj))

    def test_budget_counts_encoded_cell_and_metadata_bytes(self):
        text = "压" * (2 * 1024 * 1024)
        sheet = Worksheet(1, [text], [text])
        self.assertLess(len(text) * 2, 8 * 1024 * 1024)
        with self.assertRaisesRegex(ValueError, "8 MiB"):
            sample_tables(Project([sheet]), 1)
        sheet = Worksheet(0, [])
        sheet.name = "\\" * (5 * 1024 * 1024)
        with self.assertRaisesRegex(ValueError, "8 MiB"):
            sample_tables(Project([sheet]), 1)


if __name__ == "__main__":
    unittest.main()
