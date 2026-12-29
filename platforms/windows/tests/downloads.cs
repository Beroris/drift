// What downloads.ps1 needs to try Drift out: web servers on this PC that stand in for sites and for
// the home network, the tool's side of `drift mcp`, and a line to Drift's own developer tools.

using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Net.Security;
using System.Net.Sockets;
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Threading;
using System.Threading.Tasks;

public static class Web {
    /// Every request there has been: "NAME host /path referer=... cookie=...".
    public static readonly ConcurrentQueue<string> Asked = new();
    /// How many slow files were cut off by the browser before they were whole.
    public static int Broken;
    public static readonly ConcurrentDictionary<string, string> Pages = new();
    static readonly ConcurrentDictionary<string, int> times = new();

    public static X509Certificate2 Certificate(params string[] names) {
        using var key = RSA.Create(2048);
        var request = new CertificateRequest("CN=Drift test", key, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
        var also = new SubjectAlternativeNameBuilder();
        foreach (var name in names) also.AddDnsName(name);
        request.CertificateExtensions.Add(also.Build());
        using var made = request.CreateSelfSigned(DateTimeOffset.UtcNow.AddDays(-1), DateTimeOffset.UtcNow.AddDays(30));
        // Windows only serves with a key it has been given as a file.
        return new X509Certificate2(made.Export(X509ContentType.Pfx), "", X509KeyStorageFlags.UserKeySet);
    }

    /// What the browser is told to take a certificate by, so that none has to be installed.
    public static string Pin(X509Certificate2 certificate) => Convert.ToBase64String(SHA256.HashData(certificate.PublicKey.ExportSubjectPublicKeyInfo()));

    public static void Listen(string name, string address, X509Certificate2 certificate) {
        var listener = new TcpListener(IPAddress.Parse(address), 443);
        listener.Start();
        new Thread(() => { while (true) { var client = listener.AcceptTcpClient(); new Thread(() => { try { Serve(name, client, certificate); } catch { } finally { client.Dispose(); } }) { IsBackground = true }.Start(); } }) { IsBackground = true }.Start();
    }

    static string plain0(string path) => path.Split('?')[0];
    /// A file with every kind of byte in it: text with marks that are easily lost, then all sorts.
    public static readonly byte[] Every = MakeEvery();
    static byte[] MakeEvery() {
        var bytes = new List<byte>(Encoding.UTF8.GetBytes("\uFEFFtext \0 \r\n \uFFFE \u2028 \ud83d\ude00"));
        for (var turn = 0; turn < 3; turn++) { bytes.AddRange(Enumerable.Repeat((byte)'a', 1 << 20)); var all = new byte[1 << 20]; new Random(turn).NextBytes(all); bytes.AddRange(all); }
        return bytes.ToArray();
    }

    static string Line(Stream stream) {
        var bytes = new List<byte>();
        for (int next; (next = stream.ReadByte()) >= 0 && next != '\n';) if (next != '\r') bytes.Add((byte)next);
        return Encoding.UTF8.GetString(bytes.ToArray());
    }

    static void Serve(string name, TcpClient client, X509Certificate2 certificate) {
        using var stream = new SslStream(client.GetStream());
        stream.AuthenticateAsServer(certificate);
        var first = Line(stream).Split(' ');
        if (first.Length < 2) return;
        string host = "", referer = "", cookie = "";
        int length = 0;
        for (string line; (line = Line(stream)) != "";) {
            var at = line.IndexOf(':');
            var value = line[(at + 1)..].Trim();
            switch (line[..at].ToLowerInvariant()) { case "host": host = value; break; case "referer": referer = value; break; case "cookie": cookie = value; break; case "content-length": length = int.Parse(value); break; }
        }
        while (length-- > 0) stream.ReadByte();
        var path = first[1];
        if (path == "/favicon.ico") { Say(stream, "404 No", "", Array.Empty<byte>()); return; }
        Asked.Enqueue($"{name} {host} {first[0]} {path} referer={referer} cookie={cookie}");
        string Query(string wanted) => path.Split('?', 2).Skip(1).SelectMany(all => all.Split('&')).Where(each => each.StartsWith(wanted + "=")).Select(each => Uri.UnescapeDataString(each[(wanted.Length + 1)..])).FirstOrDefault() ?? "";
        const string file = "Content-Type: application/octet-stream\r\n";
        const string model = file + "Content-Disposition: attachment; filename=\"model.stl\"\r\n";
        if (plain0(path) == "/every") { Say(stream, "200 OK", file + "Content-Disposition: attachment; filename=\"every.bin\"\r\n", Every); return; }
        var body = Encoding.ASCII.GetBytes("solid made up\nendsolid made up\n");
        var plain = path.Split('?')[0];
        if (plain.StartsWith("/case/")) Say(stream, "200 OK", "Content-Type: text/html; charset=utf-8\r\nSet-Cookie: who=owner; Path=/; HttpOnly; Secure\r\n", Encoding.UTF8.GetBytes("<!doctype html><title>Case</title><body style='margin:60px'>" + (Pages.TryGetValue(plain[6..], out var page) ? page : "no such case")));
        else if (plain == "/to") Say(stream, "302 There", "Location: " + Query("at") + "\r\n", Array.Empty<byte>());
        else if (plain == "/keep") Say(stream, "307 There", "Location: " + Query("at") + "\r\n", Array.Empty<byte>());
        else if (plain == "/link") Say(stream, "200 OK", "Content-Type: text/plain\r\n", Encoding.ASCII.GetBytes("https://cdn.example.net/model.stl"));
        else if (plain == "/page") Say(stream, "200 OK", "Content-Type: text/html\r\n", Encoding.ASCII.GetBytes("<!doctype html><title>A page</title>A page"));
        else if (plain == "/ad") Say(stream, "200 OK", "Content-Type: text/html\r\n", Encoding.ASCII.GetBytes("<!doctype html><script>onmessage=()=>location='https://cdn.example.net/model.stl?from=advert'</script>"));
        else if (plain == "/shown.obj") Say(stream, "200 OK", "Content-Type: text/plain\r\n", Encoding.ASCII.GetBytes("v 0 0 0\n"));
        else if (plain == "/inline") Say(stream, "200 OK", "Content-Type: text/plain\r\nContent-Disposition: inline; filename=\"part.obj\"\r\n", Encoding.ASCII.GetBytes("v 0 0 0\n"));
        else if (plain == "/named") Say(stream, "200 OK", file + "Content-Disposition: attachment; filename*=UTF-8''" + Uri.EscapeDataString(Query("as")) + "\r\n", body);
        else if (plain == "/disguised") Say(stream, "200 OK", "Content-Type: model/stl\r\nContent-Disposition: attachment; filename=\"model.stl\"\r\n", Encoding.ASCII.GetBytes("MZ not a model"));
        else if (plain == "/status") Say(stream, Query("is") + " No", "Content-Type: text/html\r\n", Encoding.ASCII.GetBytes("Go away, robot"));
        else if (plain == "/large") { Head(stream, "200 OK", model + "Content-Length: 1100000000\r\n"); Pour(stream, 1100000000, 0); }
        else if (plain == "/endless") { Head(stream, "200 OK", model); Pour(stream, 1200000000, 0); }
        else if (plain == "/half") {
            // The first gets half a file, from a site that says it can be asked for the rest. The next is sent on.
            if (times.AddOrUpdate(path, 1, (_, before) => before + 1) > 1) { Say(stream, "302 There", "Location: https://evil.example.org/model.stl\r\n", Array.Empty<byte>()); return; }
            Head(stream, "200 OK", model + "Content-Length: 200000\r\nAccept-Ranges: bytes\r\nETag: \"one\"\r\nLast-Modified: Wed, 01 Jan 2025 00:00:00 GMT\r\n");
            Pour(stream, 100000, 20000);
            if (Query("how") == "cut") client.Client.Close(0);
        }
        else if (plain == "/once") {
            if (times.AddOrUpdate(path, 1, (_, before) => before + 1) > 1) Say(stream, "200 OK", "Content-Type: text/html\r\n", Encoding.ASCII.GetBytes("<!doctype html><title>Gone</title>That link has been used"));
            else Say(stream, "200 OK", model, body);
        }
        // A few bytes a second, for as long as anyone takes them.
        else if (plain == "/drip") { Head(stream, "200 OK", model + "Content-Length: 900000\r\n"); Pour(stream, 900000, 200); }
        else if (plain == "/late") { Thread.Sleep(Query("for") is { Length: > 0 } seconds ? int.Parse(seconds) * 1000 : 2500); Say(stream, "200 OK", file + "Content-Disposition: attachment; filename=late.stl\r\n", body); }
        else if (plain == "/wait") { Thread.Sleep(2500); Say(stream, "302 There", "Location: https://cdn.example.net/after.stl\r\n", Array.Empty<byte>()); }
        else if (plain == "/chunks") {
            // In pieces, with no word of how long it is. Unless it's whole, the end never comes.
            Head(stream, "200 OK", model + "Transfer-Encoding: chunked\r\n");
            for (var piece = 0; piece < 4; piece++) { stream.Write(Encoding.ASCII.GetBytes("2710\r\n" + new string('x', 10000) + "\r\n")); stream.Flush(); Thread.Sleep(100); }
            if (Query("whole") == "1") stream.Write(Encoding.ASCII.GetBytes("0\r\n\r\n"));
        }
        else if (plain == "/big") { Head(stream, "200 OK", model + "Content-Length: 150000000\r\n"); Pour(stream, 150000000, 0); }
        else if (plain == "/sw.js") Say(stream, "200 OK", "Content-Type: text/javascript\r\n", Encoding.ASCII.GetBytes("oninstall=()=>skipWaiting();onactivate=e=>e.waitUntil(clients.claim());onfetch=e=>e.respondWith(fetch(e.request))"));
        else if (plain == "/slow") { var seconds = int.Parse(Query("for")); Head(stream, "200 OK", model + "Content-Length: " + seconds * 4000 + "\r\n"); Pour(stream, seconds * 4000, 1000); }
        else Say(stream, "200 OK", model, body);
    }

    static void Head(Stream stream, string status, string headers) => stream.Write(Encoding.UTF8.GetBytes($"HTTP/1.1 {status}\r\n{headers}Cache-Control: no-store\r\nConnection: close\r\n\r\n"));
    static void Say(Stream stream, string status, string headers, byte[] body) { Head(stream, status, headers + $"Content-Length: {body.Length}\r\n"); stream.Write(body); stream.Flush(); }
    /// Sends that many bytes, as fast as they're taken or in pieces a quarter of a second apart.
    static void Pour(Stream stream, long left, int piece) {
        var block = new byte[piece > 0 ? piece : 1 << 20];
        if (piece == 0) new Random(1).NextBytes(block);
        try { while (left > 0) { var now = (int)Math.Min(left, block.Length); stream.Write(block, 0, now); stream.Flush(); left -= now; if (piece > 0) Thread.Sleep(250); } }
        catch { Interlocked.Increment(ref Broken); throw; }
    }
}

/// The tool's side: `drift mcp`, spoken to as an AI tool would.
public sealed class Tool : IDisposable {
    readonly Process process;
    readonly ConcurrentDictionary<int, TaskCompletionSource<string>> waiting = new();
    int number;
    public Tool(string exe, string name) {
        process = Process.Start(new ProcessStartInfo(exe, "mcp") { RedirectStandardInput = true, RedirectStandardOutput = true, UseShellExecute = false, CreateNoWindow = true, StandardOutputEncoding = new UTF8Encoding(false), StandardInputEncoding = new UTF8Encoding(false) });
        new Thread(() => {
            for (string line; (line = process.StandardOutput.ReadLine()) != null;) {
                var answer = JsonNode.Parse(line);
                if (answer["id"] is JsonNode id && waiting.TryRemove(id.GetValue<int>(), out var wait)) wait.TrySetResult(answer["result"]?["content"] is JsonArray parts ? string.Join("\n", parts.Select(part => part["text"]?.GetValue<string>())) : line);
            }
        }) { IsBackground = true }.Start();
        Ask("initialize", new JsonObject { ["protocolVersion"] = "2025-06-18", ["capabilities"] = new JsonObject(), ["clientInfo"] = new JsonObject { ["name"] = name, ["version"] = "1" } }).Wait(10000);
    }
    Task<string> Ask(string method, JsonNode parameters) {
        var id = Interlocked.Increment(ref number);
        var wait = waiting[id] = new(TaskCreationOptions.RunContinuationsAsynchronously);
        lock (process) { process.StandardInput.WriteLine(new JsonObject { ["jsonrpc"] = "2.0", ["id"] = id, ["method"] = method, ["params"] = parameters }.ToJsonString()); process.StandardInput.Flush(); }
        return wait.Task;
    }
    public Task<string> Start(string tool, string arguments) => Ask("tools/call", new JsonObject { ["name"] = tool, ["arguments"] = JsonNode.Parse(arguments) });
    public string Call(string tool, string arguments, int seconds = 70) { var task = Start(tool, arguments); return task.Wait(seconds * 1000) ? task.Result : "NO ANSWER"; }
    public void Dispose() { try { process.Kill(); process.WaitForExit(3000); } catch { } }
}

/// Drift's developer tools, which it opens only when it's started for tests.
public static class Inside {
    public static int Port = 9341;
    static readonly HttpClient http = new() { Timeout = TimeSpan.FromSeconds(5) };
    public static string[] Pages() => JsonNode.Parse(http.GetStringAsync($"http://127.0.0.1:{Port}/json").Result).AsArray().Select(each => each["type"] + " " + each["url"]).ToArray();
    /// Runs `code` in the page whose address has `part` in it, and gives what it comes to as JSON.
    public static string Run(string part, string code) {
        var page = JsonNode.Parse(http.GetStringAsync($"http://127.0.0.1:{Port}/json").Result).AsArray().FirstOrDefault(each => each["url"].GetValue<string>().Contains(part) && each["type"].GetValue<string>() is "page" or "webview") ?? throw new Exception("no page " + part);
        using var socket = new ClientWebSocket();
        using var limit = new CancellationTokenSource(15000);
        socket.ConnectAsync(new Uri(page["webSocketDebuggerUrl"].GetValue<string>()), limit.Token).Wait();
        var ask = new JsonObject { ["id"] = 1, ["method"] = "Runtime.evaluate", ["params"] = new JsonObject { ["expression"] = code, ["awaitPromise"] = true, ["returnByValue"] = true, ["userGesture"] = true } };
        socket.SendAsync(Encoding.UTF8.GetBytes(ask.ToJsonString()), WebSocketMessageType.Text, true, limit.Token).Wait();
        var buffer = new byte[1 << 16];
        while (true) {
            using var whole = new MemoryStream();
            WebSocketReceiveResult part2;
            do { part2 = socket.ReceiveAsync(buffer, limit.Token).Result; whole.Write(buffer, 0, part2.Count); } while (!part2.EndOfMessage);
            var answer = JsonNode.Parse(Encoding.UTF8.GetString(whole.ToArray()));
            if (answer["id"]?.GetValue<int>() != 1) continue;
            if (answer["result"]?["exceptionDetails"] is JsonNode wrong) throw new Exception(wrong["exception"]?["description"]?.ToString() ?? wrong.ToString());
            return answer["result"]["result"]["value"]?.ToJsonString() ?? "null";
        }
    }
}
