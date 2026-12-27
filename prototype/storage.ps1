param([string]$Db,[string]$Title,[string]$Lib='winsqlite3')
$ErrorActionPreference='Stop'
Add-Type -TypeDefinition (@'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class Sq {
 const string L="LIBNAME";
 [DllImport(L)] static extern int sqlite3_open_v2(byte[] f,out IntPtr db,int flags,IntPtr v);
 [DllImport(L)] static extern int sqlite3_busy_timeout(IntPtr db,int ms);
 [DllImport(L)] static extern int sqlite3_prepare_v2(IntPtr db,byte[] q,int n,out IntPtr s,IntPtr t);
 [DllImport(L)] static extern int sqlite3_bind_text(IntPtr s,int i,byte[] v,int n,IntPtr d);
 [DllImport(L)] static extern int sqlite3_step(IntPtr s);
 [DllImport(L)] static extern int sqlite3_finalize(IntPtr s);
 [DllImport(L)] static extern int sqlite3_column_count(IntPtr s);
 [DllImport(L)] static extern IntPtr sqlite3_column_text(IntPtr s,int i);
 [DllImport(L)] static extern int sqlite3_column_bytes(IntPtr s,int i);
 [DllImport(L)] static extern IntPtr sqlite3_errmsg(IntPtr db);
 [DllImport(L)] static extern IntPtr sqlite3_libversion();
 [DllImport(L)] static extern int sqlite3_close(IntPtr db);
 public static void Close(){sqlite3_close(db);}
 static byte[] Z(string s){return Encoding.UTF8.GetBytes(s+"\0");}
 static string S(IntPtr p,int n){if(p==IntPtr.Zero)return null;byte[] b=new byte[n];Marshal.Copy(p,b,0,n);return Encoding.UTF8.GetString(b);}
 static IntPtr db;
 public static string Version(){return Marshal.PtrToStringAnsi(sqlite3_libversion());}
 static Exception E(){return new Exception(Marshal.PtrToStringAnsi(sqlite3_errmsg(db)));}
 public static void Open(string f){if(sqlite3_open_v2(Z(f),out db,2,IntPtr.Zero)!=0)throw E();sqlite3_busy_timeout(db,5000);}
 public static List<string[]> Run(string q,params string[] a){
  IntPtr s;if(sqlite3_prepare_v2(db,Z(q),-1,out s,IntPtr.Zero)!=0)throw E();
  try{for(int i=0;i<a.Length;i++){byte[] b=Encoding.UTF8.GetBytes(a[i]);sqlite3_bind_text(s,i+1,b,b.Length,new IntPtr(-1));}
   List<string[]> r=new List<string[]>();int c;while((c=sqlite3_step(s))==100){int n=sqlite3_column_count(s);string[] w=new string[n];for(int i=0;i<n;i++){IntPtr p=sqlite3_column_text(s,i);w[i]=S(p,sqlite3_column_bytes(s,i));}r.Add(w);}
   if(c!=101)throw E();return r;}finally{sqlite3_finalize(s);}}
}
'@ -replace 'LIBNAME',$Lib)
[Sq]::Open($Db); "sqlite $([Sq]::Version()), PowerShell $($PSVersionTable.PSVersion)"
foreach($r in [Sq]::Run('select data from tasks')){ "read: " + ($r[0]|ConvertFrom-Json).description }
$u=[guid]::NewGuid().ToString(); $now=[DateTimeOffset]::UtcNow; $e="$($now.ToUnixTimeSeconds())"
$t=[ordered]@{description=$Title;entry=$e;modified=$e;status='pending';project='셸'}
[void][Sq]::Run('begin immediate')
[void][Sq]::Run("insert into operations(data) values('""UndoPoint""')")
[void][Sq]::Run('insert into operations(data) values(?)',(@{Create=@{uuid=$u}}|ConvertTo-Json -Compress))
foreach($k in $t.Keys){$o=[ordered]@{Update=[ordered]@{uuid=$u;property=$k;old_value=$null;value=$t[$k];timestamp=$now.ToString('yyyy-MM-ddTHH:mm:ss.fffffffZ')}};[void][Sq]::Run('insert into operations(data) values(?)',($o|ConvertTo-Json -Compress))}
[void][Sq]::Run('insert into tasks(uuid,data) values(?,?)',$u,($t|ConvertTo-Json -Compress))
[void][Sq]::Run('insert into working_set(id,uuid) select coalesce(max(id),0)+1,? from working_set',$u)
[void][Sq]::Run('commit'); [Sq]::Close(); "added $u"
