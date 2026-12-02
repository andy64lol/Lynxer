#pragma once

#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

namespace lynxer {

// Directory containing the running executable (fallback: '.').
std::string executableDirectory();

// The directory the interpreter's stdlib lives in. Normally `<exeDir>/stdlib`;
// for a Windows install, where the launcher is a copy in `<prefix>/bin`, it
// falls back to `<prefix>/lib/lynxer/stdlib`.
std::string stdlibDirectory();

// Full path of the running executable (fallback: empty).
std::string executablePath();

// True when this executable is part of an installed Arch Linux package.
// Combines a system prefix (`/usr/...`) with a matching entry in pacman's
// local database, so a locally built binary dropped in /usr isn't mistaken
// for a package-managed one.
bool installedViaArchPackage(const std::string& packageName);

// Loads lynxer.config from the executable directory (or the working
// directory). When the file is missing the compiled-in defaults are used, so
// the binary behaves identically to a distribution that ships the file.
class Config {
public:
    static const Config& instance();

    // Value for a configuration key, or fallback when the key is absent.
    std::string get(const std::string& key, const std::string& fallback) const;

    // Replaces 'search' with 'replacement' in a configuration value.
    std::string format(const std::string& key, const std::string& fallback,
                       const std::string& search,
                       const std::string& replacement) const;

    // Render a configured message with any number of {N} placeholders.
    // The fallback is used when the key is absent, so behaviour is identical
    // to a distribution that ships no lynxer.config file.
    std::string render(
        const std::string& key, const std::string& fallback,
        const std::vector<std::pair<std::string, std::string>>& values) const;

private:
    Config();

    void setDefault(const std::string& key, const std::string& value);

    std::unordered_map<std::string, std::string> values_;
};

} // namespace lynxer
