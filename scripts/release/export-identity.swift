// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Exports one code-signing identity (certificate + private key) from the
// keychain as a password-protected .p12. `security export` can only export
// every identity at once; this picks the one with the given SHA-1.
//
//   P12_PASSWORD=… swift export-identity.swift <SHA-1> <out.p12>
//
// macOS asks before letting the private key leave the keychain.

import CryptoKit
import Foundation
import Security

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("export-identity: \(message)\n".utf8))
    exit(1)
}

func describe(_ status: OSStatus) -> String {
    (SecCopyErrorMessageString(status, nil) as String?) ?? "OSStatus \(status)"
}

let args = CommandLine.arguments
guard args.count == 3 else { fail("usage: export-identity.swift <SHA-1> <out.p12>") }
let wanted = args[1].uppercased()
let outPath = args[2]
guard let password = ProcessInfo.processInfo.environment["P12_PASSWORD"], !password.isEmpty else {
    fail("set P12_PASSWORD")
}

let query: [String: Any] = [
    kSecClass as String: kSecClassIdentity,
    kSecReturnRef as String: true,
    kSecMatchLimit as String: kSecMatchLimitAll,
]
var found: CFTypeRef?
let status = SecItemCopyMatching(query as CFDictionary, &found)
guard status == errSecSuccess, let identities = found as? [SecIdentity] else {
    fail("couldn't list identities: \(describe(status))")
}

func sha1(of identity: SecIdentity) -> String? {
    var cert: SecCertificate?
    guard SecIdentityCopyCertificate(identity, &cert) == errSecSuccess, let cert else { return nil }
    let der = SecCertificateCopyData(cert) as Data
    return Insecure.SHA1.hash(data: der).map { String(format: "%02X", $0) }.joined()
}

guard let identity = identities.first(where: { sha1(of: $0) == wanted }) else {
    fail("no identity with SHA-1 \(wanted) in the keychain")
}

let passphrase = password as CFString
var params = SecItemImportExportKeyParameters()
params.version = UInt32(SEC_KEY_IMPORT_EXPORT_PARAMS_VERSION)
params.passphrase = Unmanaged.passUnretained(passphrase)
var exported: CFData?
let exportStatus = withExtendedLifetime(passphrase) {
    SecItemExport(identity, .formatPKCS12, [], &params, &exported)
}
guard exportStatus == errSecSuccess, let data = exported as Data? else {
    fail("export failed: \(describe(exportStatus))")
}

guard FileManager.default.createFile(
    atPath: outPath, contents: data, attributes: [.posixPermissions: 0o600])
else { fail("couldn't write \(outPath)") }
