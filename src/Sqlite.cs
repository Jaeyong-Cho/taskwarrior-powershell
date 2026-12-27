// The SQLite calls that PowerShell cannot make itself. Windows PowerShell 5.1 compiles this, so C# 5.
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

namespace TaskwarriorPowerShell
{
    public sealed class Sqlite : IDisposable
    {
        const string Lib = "winsqlite3"; // the module replaces this off Windows

        [DllImport(Lib)] static extern int sqlite3_open_v2(byte[] file, out IntPtr db, int flags, IntPtr vfs);
        [DllImport(Lib)] static extern int sqlite3_busy_timeout(IntPtr db, int ms);
        [DllImport(Lib)] static extern int sqlite3_prepare_v2(IntPtr db, byte[] sql, int bytes, out IntPtr statement, IntPtr tail);
        [DllImport(Lib)] static extern int sqlite3_bind_text(IntPtr statement, int index, byte[] value, int bytes, IntPtr destructor);
        [DllImport(Lib)] static extern int sqlite3_step(IntPtr statement);
        [DllImport(Lib)] static extern int sqlite3_finalize(IntPtr statement);
        [DllImport(Lib)] static extern int sqlite3_column_count(IntPtr statement);
        [DllImport(Lib)] static extern IntPtr sqlite3_column_text(IntPtr statement, int column);
        [DllImport(Lib)] static extern int sqlite3_column_bytes(IntPtr statement, int column);
        [DllImport(Lib)] static extern IntPtr sqlite3_errmsg(IntPtr db);
        [DllImport(Lib)] static extern int sqlite3_close(IntPtr db);

        IntPtr db;

        public Sqlite(string path)
        {
            const int readWriteCreate = 2 | 4;
            if (sqlite3_open_v2(Utf8(path + "\0"), out db, readWriteCreate, IntPtr.Zero) != 0)
            {
                Exception error = Error();
                Dispose();
                throw error;
            }
            sqlite3_busy_timeout(db, 5000);
        }

        public void Dispose()
        {
            sqlite3_close(db);
            db = IntPtr.Zero;
        }

        // Runs one statement. A NULL column is a null string.
        public List<string[]> Query(string sql, params string[] args)
        {
            IntPtr statement;
            if (sqlite3_prepare_v2(db, Utf8(sql + "\0"), -1, out statement, IntPtr.Zero) != 0) throw Error();
            try
            {
                for (int i = 0; i < args.Length; i++)
                {
                    byte[] value = Utf8(args[i]);
                    sqlite3_bind_text(statement, i + 1, value, value.Length, new IntPtr(-1));
                }
                List<string[]> rows = new List<string[]>();
                int result;
                while ((result = sqlite3_step(statement)) == 100)
                {
                    string[] row = new string[sqlite3_column_count(statement)];
                    for (int i = 0; i < row.Length; i++)
                    {
                        IntPtr text = sqlite3_column_text(statement, i);
                        row[i] = Text(text, sqlite3_column_bytes(statement, i));
                    }
                    rows.Add(row);
                }
                if (result != 101) throw Error();
                return rows;
            }
            finally { sqlite3_finalize(statement); }
        }

        // A string as a JSON literal.
        public static string Quote(string value)
        {
            StringBuilder json = new StringBuilder("\"");
            foreach (char c in value)
            {
                if (c == '"' || c == '\\') json.Append('\\').Append(c);
                else if (c == '\n') json.Append("\\n");
                else if (c == '\r') json.Append("\\r");
                else if (c == '\t') json.Append("\\t");
                else if (c < ' ') json.AppendFormat("\\u{0:x4}", (int)c);
                else json.Append(c);
            }
            return json.Append('"').ToString();
        }

        static byte[] Utf8(string s) { return Encoding.UTF8.GetBytes(s); }

        static string Text(IntPtr pointer, int length)
        {
            if (pointer == IntPtr.Zero) return null;
            byte[] bytes = new byte[length];
            Marshal.Copy(pointer, bytes, 0, length);
            return Encoding.UTF8.GetString(bytes);
        }

        Exception Error()
        {
            IntPtr message = sqlite3_errmsg(db);
            int length = 0;
            while (Marshal.ReadByte(message, length) != 0) length++;
            return new Exception(Text(message, length));
        }
    }
}
