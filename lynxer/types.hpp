#pragma once

#include "ast.hpp"

#include <functional>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

namespace lynxer {

// Program-level named types (structs, classes, enums). Declared between
// fn setup() and fn main(); the parser fills the registry and the
// runtime consults it for named-type assignments, construction, and method
// dispatch.
struct NamedField {
    std::string type;
    std::string name;
    bool constant = false;
};

struct ClassMethod {
    std::string name;
    int sourceLine = 0;
    int sourceColumn = 0;
    std::vector<std::pair<std::string, std::string>> params;  // type, name
    std::string returnType;
    StatementList body;
};

struct StructGenericParam {
    std::string typeName;   // T
    std::string bindsField;  // value (field name to infer from)
};

struct StructDef {
    std::string name;
    std::vector<NamedField> fields;
    std::vector<ClassMethod> methods;
    std::shared_ptr<void> moduleEnvironment;
    std::vector<StructGenericParam> genericParams;
};

struct ClassFieldDef {
    std::string type;
    std::string name;
    bool constant = false;
    ExpressionPtr initializer;
};

struct ClassDef {
    std::string name;
    std::string parent;
    std::vector<ClassFieldDef> fields;
    std::vector<ClassMethod> methods;
    // A `template` is stored in the same registry as a legacy `class`; the
    // flag only changes how construction binds arguments. Header parameters
    // are also materialized as fields, so `this.name` works inside methods.
    bool isTemplate = false;
    std::vector<std::pair<std::string, std::string>> constructorParams;
    std::shared_ptr<void> moduleEnvironment;
};

struct EnumVariant {
    std::string name;
    std::vector<NamedField> fields;
};

struct EnumGenericParam {
    std::string typeName;   // T
    std::string bindsField;  // field name to infer from
};

struct EnumDef {
    std::string name;
    std::vector<EnumVariant> variants;
    std::vector<EnumGenericParam> genericParams;
};

class TypeRegistry {
public:
    static TypeRegistry& instance();

    static void reset();

    StructDef* findStruct(const std::string& name);
    ClassDef* findClass(const std::string& name);
    EnumDef* findEnum(const std::string& name);

    bool hasNamedType(const std::string& name) const;
    bool hasTypeAlias(const std::string& name) const;
    std::string resolveTypeAlias(const std::string& name) const;

    // Visits every registered class/struct in place.
    void forEachClass(const std::function<void(ClassDef&)>& visitor);
    void forEachStruct(const std::function<void(StructDef&)>& visitor);

    void addStruct(StructDef def);
    void addClass(ClassDef def);
    void addEnum(EnumDef def);
    void addTypeAlias(std::string name, std::string target);

private:
    TypeRegistry() = default;

    std::unordered_map<std::string, StructDef> structs_;
    std::unordered_map<std::string, ClassDef> classes_;
    std::unordered_map<std::string, EnumDef> enums_;
    std::unordered_map<std::string, std::string> typeAliases_;
};

// Class helpers walk the single-inheritance chain from the requested class
// toward its parent classes.
bool classIsA(const std::string& actual, const std::string& expected);
const ClassMethod* findClassMethod(const ClassDef* definition,
                                   const std::string& name);
const ClassMethod* findStructMethod(const StructDef* definition,
                                    const std::string& name);
std::vector<const ClassDef*> classLineage(const ClassDef* definition);

// Whether a runtime value satisfies a Lynxer declaration type (docs/types.md
// and the Python type_matches semantics: checks without coercion).
bool typeMatches(const std::string& type, const Value& value);

} // namespace lynxer
